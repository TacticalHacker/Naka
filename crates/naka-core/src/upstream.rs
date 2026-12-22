//! Starting one MCP server and getting it ready: run its command, do the
//! MCP handshake with it, and ask for its tools.
//!
//! Naka plays the agent's part here. Once this is done the server is ready
//! for tool calls, and `proxy.rs` takes over its pipes.

use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::config::ServerConfig;
use crate::gate::METHOD_NOT_FOUND;

/// The MCP version Naka asks servers for. A server that only knows an older
/// one answers with that, which is fine: Naka only uses parts that haven't
/// changed.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// How long a server gets to start and list its tools. Long, because the
/// first `npx -y ...` run downloads the server.
const START_TIMEOUT: Duration = Duration::from_secs(120);

/// A started server, handshake done, ready for calls.
pub struct Upstream {
    /// The server ID from naka.toml.
    pub id: String,
    /// The command line it was started with, for the log.
    pub command: Vec<String>,
    /// The server's own name and version, such as
    /// `secure-filesystem-server 0.2.0`, if it gave one.
    pub info: Option<String>,
    /// Its tools, exactly as it listed them.
    pub tools: Vec<Value>,
    /// How long starting took.
    pub took: Duration,
    pub child: Child,
    pub stdin: ChildStdin,
    /// Its stdout, read one line at a time.
    pub lines: Lines<BufReader<ChildStdout>>,
}

impl Upstream {
    /// Starts the server for `id` and gets it ready. Fails with a sentence
    /// saying what went wrong.
    pub async fn start(id: &str, config: &ServerConfig) -> Result<Upstream, String> {
        let started = Instant::now();
        let command = config.command_line();
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The server's own error messages go to Naka's stderr, so they
            // still reach the agent's logs.
            .stderr(Stdio::inherit())
            // If Naka stops, stop the server too.
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not run [{}]: {e}", command.join(" ")))?;
        let stdin = child.stdin.take().expect("stdin was piped above");
        let stdout = child.stdout.take().expect("stdout was piped above");

        let mut handshake = Handshake {
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 0,
        };
        // `timeout` wraps any future: if it isn't done in time, it's
        // dropped and we get an error. Like `Promise.race` with a timer,
        // except the slow side is really stopped, not just ignored.
        let ready = tokio::time::timeout(START_TIMEOUT, handshake.run()).await;
        let (info, tools) = match ready {
            Ok(result) => result?,
            Err(_) => {
                return Err(format!(
                    "did not finish starting within [{}]s",
                    START_TIMEOUT.as_secs()
                ));
            }
        };

        Ok(Upstream {
            id: id.to_string(),
            command,
            info,
            tools,
            took: started.elapsed(),
            child,
            stdin: handshake.stdin,
            lines: handshake.lines,
        })
    }
}

/// The pipes to a server while Naka does the handshake with it.
struct Handshake {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl Handshake {
    /// initialize, then initialized, then tools/list (page by page).
    /// Returns the server's name and version, and its tools.
    async fn run(&mut self) -> Result<(Option<String>, Vec<Value>), String> {
        // No client capabilities: Naka can't answer requests such as
        // `roots/list` for the agent yet, so it doesn't offer to.
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "naka", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let info = name_and_version(&init["serverInfo"]);
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;

        // A server may split a long tool list into pages. Each answer says
        // where the next page starts (`nextCursor`), until there are no more.
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.request("tools/list", params).await?;
            if let Some(list) = page["tools"].as_array() {
                for tool in list {
                    tools.push(tool.clone());
                }
            }
            match page["nextCursor"].as_str() {
                Some(next) => cursor = Some(next.to_string()),
                None => break,
            }
        }
        Ok((info, tools))
    }

    /// Sends a request and waits for its answer, skipping anything else the
    /// server says in between (log notifications, for example).
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;

        loop {
            let line = match self.lines.next_line().await {
                Ok(Some(line)) => line,
                Ok(None) => return Err(format!("stopped before answering [{method}]")),
                Err(e) => return Err(format!("could not read its answer to [{method}]: {e}")),
            };
            // Not JSON (some servers print a banner): skip it.
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            // The server is asking *us* something. Say no, so it isn't left
            // waiting, and keep reading.
            if msg["method"].is_string() && !msg["id"].is_null() {
                self.send(json!({
                    "jsonrpc": "2.0",
                    "id": msg["id"],
                    "error": { "code": METHOD_NOT_FOUND, "message": "Naka does not answer requests while starting" }
                }))
                .await?;
                continue;
            }
            if msg["id"] != json!(id) {
                continue;
            }
            if let Some(error) = msg["error"]["message"].as_str() {
                return Err(format!("answered [{method}] with an error: {error}"));
            }
            return Ok(msg["result"].clone());
        }
    }

    async fn send(&mut self, message: Value) -> Result<(), String> {
        let line = format!("{message}\n");
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("could not write to it: {e}"))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("could not write to it: {e}"))
    }
}

/// "name version" from an MCP `serverInfo` object, or None.
fn name_and_version(info: &Value) -> Option<String> {
    let name = info["name"].as_str()?;
    Some(match info["version"].as_str() {
        Some(version) => format!("{name} {version}"),
        None => name.to_string(),
    })
}
