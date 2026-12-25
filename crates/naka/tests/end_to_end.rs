//! End-to-end tests: the real `naka` program, started the way Claude Code
//! starts it, in front of a real (fake) MCP server.
//!
//! Each file in a crate's `tests/` folder is an *integration test*: Cargo
//! builds it as a separate program that can only use the crate from the
//! outside, the way a user would. Here that means running the `naka`
//! binary itself. `env!("CARGO_BIN_EXE_naka")` is the path Cargo built it
//! to, filled in while compiling.
//!
//! The server is `naka-fake-server` (in `crates/naka-fake-server`), so these
//! tests need no Node.js and no network.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

/// The `naka` program Cargo built for these tests.
const NAKA: &str = env!("CARGO_BIN_EXE_naka");

/// The fake server, built next to `naka`.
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

/// A fresh folder for one test, so tests running at the same time never
/// share a config or log file.
fn test_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("naka-e2e-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp folder");
    dir
}

/// Writes `naka.toml` into `dir`: the fake server as `fake`, a log file in
/// `dir`, and the given rules. Paths go in TOML 'literal strings' (single
/// quotes), where a backslash in a Windows path needs no escaping.
fn write_config(dir: &Path, rules: &str) -> PathBuf {
    let text = format!(
        "[naka]\nlog_file = '{log}'\n\n[servers.fake]\ncommand = '{server}'\n\n{rules}\n",
        log = dir.join("naka.log").display(),
        server = fake_server().display(),
    );
    let path = dir.join("naka.toml");
    std::fs::write(&path, text).expect("write config");
    path
}

/// Runs `naka <config>`, sends `messages` as the agent would, hangs up, and
/// returns what Naka printed. Every message goes before the hang-up, so
/// this also checks that Naka waits for answers to calls already sent.
fn run_naka(config: &Path, messages: &[Value]) -> Output {
    let mut child = Command::new(NAKA)
        .arg(config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("naka starts");
    let mut stdin = child.stdin.take().expect("stdin was piped");
    for message in messages {
        writeln!(stdin, "{message}").expect("write to naka");
    }
    // Dropping stdin closes it: the agent has hung up.
    drop(stdin);
    child.wait_with_output().expect("naka finishes")
}

/// Naka's answers, by the id the agent gave each request.
fn answer(output: &Output, id: u64) -> Value {
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let message: Value = serde_json::from_str(line).expect("every stdout line is JSON");
        if message["id"] == id {
            return message;
        }
    }
    panic!("no answer with id {id} in:\n{text}");
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn call(id: u64, tool: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    )
}

#[test]
fn routes_calls_checks_rules_and_waits_for_answers() {
    let dir = test_folder("routes");
    let config = write_config(
        &dir,
        r#"[[agents]]
agent = "claude"
allowed_tools = ["fake/echo", "fake/slow"]"#,
    );
    let output = run_naka(
        &config,
        &[
            request(
                0,
                "initialize",
                json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
            ),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            request(1, "tools/list", json!({})),
            call(2, "fake__echo", json!({ "text": "hello" })),
            call(3, "fake__add", json!({ "a": 2, "b": 3 })),
            call(4, "fake__slow", json!({})),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Both pages of tools were read, and `add` is hidden: no rule allows it.
    let mut names = Vec::new();
    for tool in answer(&output, 1)["result"]["tools"].as_array().unwrap() {
        names.push(tool["name"].as_str().unwrap().to_string());
    }
    assert_eq!(names, ["fake__echo", "fake__slow"]);

    // Allowed: reached the server and came back.
    assert_eq!(answer(&output, 2)["result"]["content"][0]["text"], "hello");

    // Denied: Naka answered, the server never saw it.
    let denied = answer(&output, 3);
    assert_eq!(denied["result"]["isError"], true);
    let text = denied["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("Naka denied this call"), "{text}");

    // Sent just before the hang-up and slow to answer, but not lost.
    assert_eq!(answer(&output, 4)["result"]["content"][0]["text"], "done");

    // The log starts with the run's details, including the server.
    let log = std::fs::read_to_string(dir.join("naka.log")).expect("log written");
    let first: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(first["direction"], "session_start");
    assert_eq!(
        first["message"]["servers"][0]["server"],
        "fake-server 1.0.0"
    );
    assert_eq!(first["message"]["servers"][0]["tools"], 4);
}

#[test]
fn refuses_to_start_with_a_broken_config() {
    let dir = test_folder("broken");
    let config = dir.join("naka.toml");
    std::fs::write(
        &config,
        "[[agents]]\nagent = \"claude\"\nallowed_tools = []\n",
    )
    .unwrap();
    let output = run_naka(&config, &[]);
    // Exit code 2 means "you started me wrong", as the usage message does.
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("naka.config.failed"), "{stderr}");
    assert!(output.stdout.is_empty(), "stdout is only for MCP messages");
}

#[test]
fn says_which_server_could_not_start() {
    let dir = test_folder("no-server");
    let config = dir.join("naka.toml");
    let text = format!(
        "[naka]\nlog_file = '{}'\n\n[servers.ghost]\ncommand = 'no-such-program-for-naka'\n\n\
         [[agents]]\nagent = \"claude\"\nallowed_tools = []\n",
        dir.join("naka.log").display()
    );
    std::fs::write(&config, text).unwrap();
    let output = run_naka(&config, &[]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("server [ghost] could not run"), "{stderr}");
}

#[test]
fn explains_the_old_command_line() {
    // Before several servers, the server's command came after the config.
    let output = Command::new(NAKA)
        .args(["naka.toml", "npx", "some-server"])
        .output()
        .expect("naka runs");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("[servers.<id>]"), "{stderr}");
}

#[test]
fn hands_secrets_to_the_server_and_masks_them() {
    let dir = test_folder("secrets");
    let text = format!(
        "[naka]\nlog_file = '{log}'\n\n[secrets]\ntoken = {{ env = \"NAKA_TEST_SECRET\" }}\n\n\
         [servers.fake]\ncommand = '{server}'\nenv = {{ API_TOKEN = \"secret:token\" }}\n\n\
         [[agents]]\nagent = \"claude\"\nallowed_tools = [\"fake/env\"]\n",
        log = dir.join("naka.log").display(),
        server = fake_server().display(),
    );
    let config = dir.join("naka.toml");
    std::fs::write(&config, text).unwrap();

    let secret = "s3cret-value-for-naka";
    let mut child = Command::new(NAKA)
        .arg(&config)
        .env("NAKA_TEST_SECRET", secret)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for message in [
        request(
            0,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
        ),
        call(1, "fake__env", json!({ "name": "API_TOKEN" })),
        call(2, "fake__env", json!({ "name": "NAKA_TEST_SECRET" })),
    ] {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();

    // The server got the token under the name it asked for, and the agent
    // only ever sees the mask.
    assert_eq!(
        answer(&output, 1)["result"]["content"][0]["text"],
        "[secret:token]"
    );
    // The variable it came from was taken out of the server's environment.
    assert_eq!(answer(&output, 2)["result"]["content"][0]["text"], "");
    // And the value is nowhere in the log.
    let log = std::fs::read_to_string(dir.join("naka.log")).unwrap();
    assert!(!log.contains(secret));
    assert!(log.contains("[secret:token]"));
}

/// The example `company-mail` plugin, built to WebAssembly once per run.
/// Needs the target: `rustup target add wasm32-unknown-unknown`.
fn company_mail_plugin() -> PathBuf {
    static BUILD: std::sync::Once = std::sync::Once::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/company-mail");
    BUILD.call_once(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let status = Command::new(cargo)
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--manifest-path",
            ])
            .arg(root.join("Cargo.toml"))
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "could not build the plugin; is the wasm32-unknown-unknown target installed?"
        );
    });
    root.join("target/wasm32-unknown-unknown/release/company_mail.wasm")
}

#[test]
fn a_plugin_denies_mail_to_outside_addresses() {
    let dir = test_folder("plugin");
    let rules = format!(
        "[[agents]]\nagent = \"claude\"\nallowed_tools = [\"fake/echo\"]\n\n\
         [[plugins]]\nname = \"company-mail\"\nfile = '{}'\ntools = [\"fake/echo\"]\nconfig = {{ domains = \"example.com\" }}\n",
        company_mail_plugin().display()
    );
    let config = write_config(&dir, &rules);
    let output = run_naka(
        &config,
        &[
            request(
                0,
                "initialize",
                json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
            ),
            call(
                1,
                "fake__echo",
                json!({ "text": "hi", "to": "bob@example.com" }),
            ),
            call(
                2,
                "fake__echo",
                json!({ "text": "hi", "to": ["bob@example.com", "eve@evil.test"] }),
            ),
        ],
    );
    assert_eq!(answer(&output, 1)["result"]["content"][0]["text"], "hi");
    let denied = answer(&output, 2);
    assert_eq!(denied["result"]["isError"], true);
    let text = denied["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("eve@evil.test is not a company address"),
        "{text}"
    );
}
