//! A tiny MCP server for Naka's end-to-end tests, in `crates/naka/tests`.
//!
//! It speaks just enough MCP over stdin and stdout to test Naka against a
//! real process, with no Node.js or network needed:
//!
//! - It answers `initialize` as `fake-server 1.0.0`, after first sending a
//!   log notification and asking Naka a question (`roots/list`), the way some
//!   real servers do. Naka should skip the first and refuse the second.
//! - It lists its tools in two pages, to test that Naka follows `nextCursor`.
//! - Tools: `echo` (returns its `text` argument), `add` (adds `a` and `b`) and
//!   `slow` (answers after half a second, to test that Naka waits for
//!   answers when the agent hangs up), and `env` (returns one of its
//!   environment variables, to test secrets).
//! - It stops when its stdin closes, as the MCP spec asks.
//!
//! Plain blocking std I/O on purpose: a test helper should be the simplest
//! thing that works.

use std::io::{BufRead, Write};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // Answers to the questions this server asked: nothing to do.
        if msg["method"].is_null() {
            continue;
        }
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg["id"].clone();
        let result = match method {
            "initialize" => {
                send(
                    &mut stdout,
                    json!({ "jsonrpc": "2.0", "method": "notifications/message",
                            "params": { "level": "info", "data": "starting" } }),
                );
                send(
                    &mut stdout,
                    json!({ "jsonrpc": "2.0", "id": "fake-roots", "method": "roots/list" }),
                );
                json!({
                    "protocolVersion": msg["params"]["protocolVersion"],
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "fake-server", "version": "1.0.0" }
                })
            }
            "tools/list" => match msg["params"]["cursor"].as_str() {
                None => json!({
                    "tools": [tool("echo"), tool("add")],
                    "nextCursor": "page-2"
                }),
                Some(_) => json!({ "tools": [tool("slow"), tool("env")] }),
            },
            "tools/call" => call(&msg["params"]),
            // Notifications have no id and get no answer.
            _ if id.is_null() => continue,
            _ => {
                send(
                    &mut stdout,
                    json!({ "jsonrpc": "2.0", "id": id,
                            "error": { "code": -32601, "message": "unknown method" } }),
                );
                continue;
            }
        };
        send(
            &mut stdout,
            json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        );
    }
}

/// A tool description with an empty input schema.
fn tool(name: &str) -> Value {
    json!({ "name": name, "inputSchema": { "type": "object" } })
}

/// Runs one tool call and returns its MCP result.
fn call(params: &Value) -> Value {
    let arguments = &params["arguments"];
    let text = match params["name"].as_str() {
        Some("echo") => arguments["text"].as_str().unwrap_or("").to_string(),
        Some("add") => {
            let sum = arguments["a"].as_i64().unwrap_or(0) + arguments["b"].as_i64().unwrap_or(0);
            sum.to_string()
        }
        // Reads one of the server's environment variables, to test secrets.
        Some("env") => {
            let name = arguments["name"].as_str().unwrap_or("");
            std::env::var(name).unwrap_or_default()
        }
        Some("slow") => {
            sleep(Duration::from_millis(500));
            "done".to_string()
        }
        _ => {
            return json!({ "content": [{ "type": "text", "text": "no such tool" }], "isError": true });
        }
    };
    json!({ "content": [{ "type": "text", "text": text }] })
}

fn send(stdout: &mut std::io::Stdout, message: Value) {
    // A failed write means Naka has gone; the read loop ends next.
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}
