//! Starting one MCP server and getting it ready: run its command, do the
//! MCP handshake with it, and ask for its tools.
//!
//! Naka plays the agent's part here. Once this is done the server is ready
//! for tool calls, and `proxy.rs` takes over its pipes.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::config::ServerConfig;
use crate::gate::METHOD_NOT_FOUND;
use crate::sandbox::{ContainerGuard, container_name};

/// The MCP version Naka asks servers for. A server that only knows an older
/// one answers with that, which is fine: Naka only uses parts that haven't
/// changed.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// How long a server gets to start and list its tools. Long, because the
/// first `pnpm dlx ...` run downloads the server.
const START_TIMEOUT: Duration = Duration::from_secs(120);

/// A started server, handshake done, ready for calls.
pub struct Upstream {
    /// For a boxed server: removes its container when dropped. Keep it as
    /// long as the server runs.
    pub container: Option<ContainerGuard>,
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

/// Every way starting a server can fail. Each message finishes the
/// sentence "server [files] ...", which `NakaError` puts in front.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("could not run [{command}]: {source}")]
    Spawn {
        command: String,
        #[source]
        source: std::io::Error,
    },
    #[error("did not finish starting within [{seconds}]s")]
    TimedOut { seconds: u64 },
    #[error("stopped before answering [{method}]")]
    Stopped { method: String },
    #[error("answered [{method}] with an error: {message}")]
    Refused { method: String, message: String },
    #[error("could not talk to it: {0}")]
    Pipe(#[source] std::io::Error),
}

impl Upstream {
    /// Starts the server for `id` and gets it ready.
    /// `env` is the server's own environment variables, secrets filled in;
    /// `hidden` are variables it must not get from Naka's environment.
    pub async fn start(
        id: &str,
        config: &ServerConfig,
        run_id: u64,
        env: &[(String, String)],
        hidden: &[String],
    ) -> Result<Upstream, StartError> {
        let started = Instant::now();
        // The server's own command, or the `docker run` that boxes it.
        let command = config.launch_line(run_id, id);
        // For a boxed server, a guard that removes its container when Naka
        // is done with it (see `ContainerGuard` in sandbox.rs). Made before
        // starting, so even a failed start cleans up.
        let container = if config.sandbox.is_some() {
            Some(ContainerGuard::new(container_name(run_id, id)))
        } else {
            None
        };
        // The builder is a value we change step by step, like a Java
        // builder object, so we can add the environment in loops.
        let mut launch = Command::new(program(&command[0]));
        launch.args(&command[1..]);
        for name in hidden {
            launch.env_remove(name);
        }
        for (name, value) in env {
            launch.env(name, value);
        }
        let mut child = launch
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The server's own error messages go to Naka's stderr, so they
            // still reach the agent's logs.
            .stderr(Stdio::inherit())
            // If Naka stops, stop the server too.
            .kill_on_drop(true)
            .spawn()
            .map_err(|source| StartError::Spawn {
                command: command.join(" "),
                source,
            })?;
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
                return Err(StartError::TimedOut {
                    seconds: START_TIMEOUT.as_secs(),
                });
            }
        };

        Ok(Upstream {
            id: id.to_string(),
            container,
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
    async fn run(&mut self) -> Result<(Option<String>, Vec<Value>), StartError> {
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
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, StartError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;

        loop {
            let line = match self.lines.next_line().await {
                Ok(Some(line)) => line,
                Ok(None) => {
                    return Err(StartError::Stopped {
                        method: method.to_string(),
                    });
                }
                Err(e) => return Err(StartError::Pipe(e)),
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
                return Err(StartError::Refused {
                    method: method.to_string(),
                    message: error.to_string(),
                });
            }
            return Ok(msg["result"].clone());
        }
    }

    async fn send(&mut self, message: Value) -> Result<(), StartError> {
        let line = format!("{message}\n");
        // `StartError::Pipe` is the case's constructor, used as a function:
        // `map_err(StartError::Pipe)` wraps the io::Error in that case.
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(StartError::Pipe)?;
        self.stdin.flush().await.map_err(StartError::Pipe)
    }
}

/// The program to start for `name`.
///
/// On macOS and Linux this is just `name`: the system looks it up in `PATH`.
/// Windows is different. There `npx` is really `npx.cmd`, a batch file, and
/// Rust's `Command` only adds `.exe` when it searches `PATH`, so
/// `Command::new("npx")` fails with "program not found". A Windows terminal
/// finds `npx.cmd` because it tries every extension in `PATHEXT`
/// (`.COM;.EXE;.BAT;.CMD`, and so on). So on Windows we do the same search
/// ourselves and start the full path, such as
/// `C:\Program Files\nodejs\npx.cmd`. Rust then runs a `.cmd` file through
/// `cmd.exe` for us, and refuses arguments it can't pass to it safely.
fn program(name: &str) -> PathBuf {
    if cfg!(windows) {
        // `split_paths` splits `PATH` on `;` on Windows (and `:` elsewhere).
        let folders: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        let pathext =
            std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        let extensions: Vec<&str> = pathext.split(';').filter(|e| !e.is_empty()).collect();
        if let Some(found) = find_program(name, &folders, &extensions) {
            return found;
        }
    }
    PathBuf::from(name)
}

/// Looks for `name` plus one of `extensions` in each of `folders`, in order,
/// the way a Windows terminal does: every extension in the first folder,
/// then every extension in the next, and so on.
///
/// Returns `None`, so the caller uses `name` as it is, when `name` already
/// has an extension (`node.exe`) or a folder in it (`C:\tools\server`),
/// or when nothing matches. Kept apart from `program` so the tests can run
/// it on any platform with folders of their own.
fn find_program(name: &str, folders: &[PathBuf], extensions: &[&str]) -> Option<PathBuf> {
    let as_path = Path::new(name);
    if as_path.extension().is_some() || as_path.components().count() != 1 {
        return None;
    }
    for folder in folders {
        for extension in extensions {
            let candidate = folder.join(format!("{name}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// "name version" from an MCP `serverInfo` object, or None.
fn name_and_version(info: &Value) -> Option<String> {
    let name = info["name"].as_str()?;
    Some(match info["version"].as_str() {
        Some(version) => format!("{name} {version}"),
        None => name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The extensions are lower case here because Linux file names are case
    // sensitive and the files below are named `.cmd`. Windows isn't, so
    // `PATHEXT`'s `.CMD` finds `npx.cmd` there.

    /// A fresh, empty folder for one test.
    fn temp_folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("naka-upstream-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_a_batch_file_by_its_extension() {
        let empty = temp_folder("empty");
        let node = temp_folder("node");
        std::fs::write(node.join("npx.cmd"), "").unwrap();
        let found = find_program("npx", &[empty, node.clone()], &[".exe", ".cmd"]);
        assert_eq!(found, Some(node.join("npx.cmd")));
    }

    #[test]
    fn tries_every_extension_in_a_folder_before_the_next_folder() {
        let first = temp_folder("first");
        let second = temp_folder("second");
        std::fs::write(first.join("tool.cmd"), "").unwrap();
        std::fs::write(second.join("tool.exe"), "").unwrap();
        let found = find_program("tool", &[first.clone(), second], &[".exe", ".cmd"]);
        assert_eq!(found, Some(first.join("tool.cmd")));
    }

    #[test]
    fn leaves_names_with_an_extension_or_a_folder_alone() {
        let node = temp_folder("alone");
        std::fs::write(node.join("node.exe.cmd"), "").unwrap();
        std::fs::write(node.join("npx.cmd"), "").unwrap();
        let folders = [node.clone()];
        assert_eq!(find_program("node.exe", &folders, &[".cmd"]), None);
        let with_folder = node.join("npx").display().to_string();
        assert_eq!(find_program(&with_folder, &folders, &[".cmd"]), None);
        assert_eq!(find_program("missing", &folders, &[".cmd"]), None);
    }
}
