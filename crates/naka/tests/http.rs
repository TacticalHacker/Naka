//! End-to-end tests for `naka serve`: agents over HTTP, each with a key.
//!
//! The tests speak HTTP by hand over a plain TCP socket, so they need no
//! HTTP client library: one request per connection, `Connection: close`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const NAKA: &str = env!("CARGO_BIN_EXE_naka");
const CLAUDE_KEY: &str = "claude-key-0123456789";
const READER_KEY: &str = "reader-key-0123456789";

fn fake_server() -> PathBuf {
    // Build it once per test run (a quick no-op when it's up to date), so a
    // stale copy from an older build is never used. `Once` runs the closure
    // the first time only, even with tests running in parallel.
    static BUILD: std::sync::Once = std::sync::Once::new();
    BUILD.call_once(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let status = Command::new(cargo)
            .args(["build", "-p", "naka-fake-server"])
            .status()
            .expect("cargo runs");
        assert!(status.success(), "could not build naka-fake-server");
    });
    let dir = Path::new(NAKA).parent().expect("naka sits in a folder");
    dir.join(format!("naka-fake-server{}", std::env::consts::EXE_SUFFIX))
}

/// A free port: ask the system for one, then let it go.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Kills Naka when the test ends, even if it fails part-way.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `naka serve` with two agents: `claude` may echo, `reader` may add.
fn start(name: &str) -> (Running, u16) {
    let dir = std::env::temp_dir().join(format!("naka-http-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let port = free_port();
    let config = format!(
        "[naka]\nlog_file = '{log}'\nlisten = '127.0.0.1:{port}'\n\n\
         [servers.fake]\ncommand = '{server}'\n\n\
         [[agents]]\nagent = \"claude\"\nallowed_tools = [\"fake/echo\"]\nkey_env = \"NAKA_TEST_CLAUDE_KEY\"\n\n\
         [[agents]]\nagent = \"reader\"\nallowed_tools = [\"fake/add\"]\nkey_env = \"NAKA_TEST_READER_KEY\"\n",
        log = dir.join("naka.log").display(),
        server = fake_server().display(),
    );
    let path = dir.join("naka.toml");
    std::fs::write(&path, config).unwrap();
    let child = Command::new(NAKA)
        .args(["serve", path.to_str().unwrap()])
        .env("NAKA_TEST_CLAUDE_KEY", CLAUDE_KEY)
        .env("NAKA_TEST_READER_KEY", READER_KEY)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("naka starts");
    let running = Running(child);
    // Wait until it listens.
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "naka never listened"
        );
        sleep(Duration::from_millis(50));
    }
    (running, port)
}

/// One HTTP response: status, headers (lowercase names) and body.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<String> {
        for (key, value) in &self.headers {
            if key == name {
                return Some(value.clone());
            }
        }
        None
    }

    /// The JSON message in the body: the whole body, or for an event
    /// stream, the last `data:` line.
    fn message(&self) -> Value {
        let mut text = self.body.trim().to_string();
        for line in self.body.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                text = data.to_string();
            }
        }
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
}

fn post(port: u16, key: &str, session: Option<&str>, body: &Value) -> Reply {
    let body = body.to_string();
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
         Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
         Authorization: Bearer {key}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(session) = session {
        request.push_str(&format!("Mcp-Session-Id: {session}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(&body);
    send(port, &request)
}

fn send(port: u16, request: &str) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let mut headers = Vec::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.push((key.trim().to_lowercase(), value.trim().to_string()));
        }
    }
    // Event streams come chunked; for these small tests, the `data:` lines
    // are all we read, so the chunk sizes in between don't matter.
    Reply {
        status,
        headers,
        body: body.to_string(),
    }
}

fn initialize(port: u16, key: &str) -> String {
    let reply = post(
        port,
        key,
        None,
        &json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        }),
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.message()["result"]["serverInfo"]["name"], "naka");
    reply.header("mcp-session-id").expect("a session id")
}

fn tool_names(port: u16, key: &str, session: &str) -> Vec<String> {
    let reply = post(
        port,
        key,
        Some(session),
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    );
    let mut names = Vec::new();
    for tool in reply.message()["result"]["tools"].as_array().unwrap() {
        names.push(tool["name"].as_str().unwrap().to_string());
    }
    names
}

#[test]
fn each_agent_signs_in_with_its_key_and_sees_its_own_tools() {
    let (_naka, port) = start("agents");

    // No key, or a wrong key: refused before anything else.
    let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} });
    assert_eq!(post(port, "", None, &hello).status, 401);
    assert_eq!(
        post(port, "not-a-real-key-at-all", None, &hello).status,
        401
    );

    let claude = initialize(port, CLAUDE_KEY);
    let reader = initialize(port, READER_KEY);
    assert_eq!(tool_names(port, CLAUDE_KEY, &claude), ["fake__echo"]);
    assert_eq!(tool_names(port, READER_KEY, &reader), ["fake__add"]);

    // A call goes to the server and back, as an event stream.
    let reply = post(
        port,
        CLAUDE_KEY,
        Some(&claude),
        &json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "fake__echo", "arguments": { "text": "over http" } }
        }),
    );
    assert_eq!(
        reply.header("content-type").as_deref(),
        Some("text/event-stream")
    );
    assert_eq!(reply.message()["result"]["content"][0]["text"], "over http");

    // The other agent's rules apply to the other agent.
    let reply = post(
        port,
        READER_KEY,
        Some(&reader),
        &json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "fake__echo", "arguments": { "text": "x" } }
        }),
    );
    assert_eq!(reply.message()["result"]["isError"], true);

    // A key can't use another agent's session.
    let stolen = post(
        port,
        READER_KEY,
        Some(&claude),
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
    );
    assert_eq!(stolen.status, 404);

    // A web page can't reach Naka through your browser.
    let from_page = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nOrigin: https://evil.example\r\n\
         Authorization: Bearer {CLAUDE_KEY}\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(send(port, &from_page).status, 403);
}

#[test]
fn refuses_to_serve_without_keys_in_the_environment() {
    let dir = std::env::temp_dir().join(format!("naka-http-{}-nokeys", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("naka.toml");
    let config = format!(
        "[naka]\nlog_file = '{}'\n\n[servers.fake]\ncommand = '{}'\n\n\
         [[agents]]\nagent = \"claude\"\nallowed_tools = []\nkey_env = \"NAKA_TEST_UNSET_KEY\"\n",
        dir.join("naka.log").display(),
        fake_server().display()
    );
    std::fs::write(&path, config).unwrap();
    let output = Command::new(NAKA)
        .args(["serve", path.to_str().unwrap()])
        .env_remove("NAKA_TEST_UNSET_KEY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("NAKA_TEST_UNSET_KEY"), "{stderr}");
}
