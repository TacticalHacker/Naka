//! Runs Naka as a stdio proxy in front of one MCP server.
//!
//! ```text
//! agent (e.g. Claude Code)  <-- stdin/stdout -->  Naka  <-- pipes -->  MCP server
//! ```
//!
//! The agent starts Naka as if it were the MCP server. Naka then starts the
//! real server itself and sits on both pipes. Each message is one line of
//! JSON. Lines from the agent go through `gate::judge` first; lines from the
//! server go straight back.
//!
//! This is the spike from `crates/naka/src/main.rs`, moved here so the binary
//! stays thin. The rules now come from the config file instead of the code.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::gate::{Verdict, judge};
use crate::message_log::{Details, Direction, LogWriter, now_ms};
use crate::policy::AgentRule;

/// Starts `server_command` (program first, then its arguments) and passes
/// messages between it and this process's stdin/stdout until the agent
/// hangs up.
///
/// Every message is also written to the file at `log_path`, one JSON line
/// each (see `message_log.rs`), so `naka replay` can show it later.
///
/// **Never print to stdout anywhere in Naka.** Stdout is the MCP channel back
/// to the agent, so a stray `println!` would arrive as a broken message. Use
/// the log file, or `eprintln!` (stderr), for anything meant for humans.
pub async fn run(
    server_command: &[String],
    rules: &[AgentRule],
    agent: &str,
    config_path: &Path,
    log_path: &Path,
) -> std::io::Result<()> {
    // `split_first` gives back `Some((first, rest))`, or None for an empty
    // slice. Turning that None into an io::Error lets `?` handle it like any
    // other failure, instead of crashing with `expect`.
    let (program, args) = server_command.split_first().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "no server command given")
    })?;

    let mut server = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // The server's stderr goes to Naka's stderr, so its error messages
        // still reach the agent's logs.
        .stderr(Stdio::inherit())
        // If Naka stops, stop the server too, instead of leaving it running.
        .kill_on_drop(true)
        .spawn()?;
    let mut to_server = server.stdin.take().expect("stdin was piped above");
    let from_server = server.stdout.take().expect("stdout was piped above");

    // One task owns stdout; everyone else sends it lines through this
    // channel. Two tasks writing to stdout directly could mix their bytes
    // together mid-line.
    let (to_client, mut client_rx) = mpsc::unbounded_channel::<String>();
    // `tokio::spawn` is like starting a Promise you don't await yet: the
    // task runs in the background, and the handle it returns lets us await
    // it later, when we shut down.
    let stdout_task = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(line) = client_rx.recv().await {
            // If the agent has gone away, writes fail. Stop quietly rather
            // than crash: there's nobody left to tell.
            if stdout
                .write_all(format!("{line}\n").as_bytes())
                .await
                .is_err()
                || stdout.flush().await.is_err()
            {
                break;
            }
        }
    });

    // Server -> agent. Server lines aren't checked yet; hiding denied tools
    // from `tools/list` is a later step.
    let server_to_client = to_client.clone();
    // Every line this run writes carries the same session number: the time
    // it started.
    let session = now_ms();
    let mut server_log = LogWriter::open(log_path, session).await?;
    // First line of the run: who Naka checks calls as, with which config,
    // in front of which server. The replay page shows this as the header.
    server_log
        .write_start(agent, config_path, server_command)
        .await?;
    let server_task = tokio::spawn(async move {
        let mut lines = BufReader::new(from_server).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            // A failed log write shouldn't cut the agent off, so `let _ =`
            // says "I know this returns a Result and I'm choosing to ignore it".
            let _ = server_log
                .write(Direction::ServerToAgent, &line, Details::default())
                .await;
            if server_to_client.send(line).is_err() {
                break;
            }
        }
    });

    // Agent -> server, judging every line on the way.
    let mut client_log = LogWriter::open(log_path, session).await?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        // Real clients don't send empty lines, but stray newlines happen.
        // There's nothing in them to forward or refuse, so skip them.
        if line.trim().is_empty() {
            continue;
        }
        match judge(&line, rules, agent) {
            Verdict::Forward { rule } => {
                // `as_deref` turns Option<String> into Option<&str>: a
                // borrowed view of the text inside, if there is any.
                let details = Details {
                    rule: rule.as_deref(),
                    ..Details::default()
                };
                client_log
                    .write(Direction::AgentToServer, &line, details)
                    .await?;
                to_server.write_all(format!("{line}\n").as_bytes()).await?;
                to_server.flush().await?;
            }
            Verdict::Reply {
                reply,
                reason,
                outcome,
                rule,
            } => {
                // Two entries: what the agent sent (and why it stopped), then
                // what Naka answered in the server's place.
                // `..Details::default()` fills in the fields not named, like
                // `{ ...defaults, outcome }` in JS; here every field is named.
                let details = Details {
                    outcome: Some(outcome),
                    reason: Some(&reason),
                    rule: rule.as_deref(),
                };
                client_log.write(Direction::Blocked, &line, details).await?;
                client_log
                    .write(Direction::NakaToAgent, &reply, Details::default())
                    .await?;
                // The stdout task only stops if the agent has gone; then
                // there's no one to reply to, so ending here is right.
                if to_client.send(reply).is_err() {
                    break;
                }
            }
        }
    }

    // The agent closed stdin, so it's finished. Shut down in order, the way
    // the MCP spec asks for stdio: close the server's stdin, give it a
    // moment to send its last replies and exit, then let the stdout task
    // write out whatever is left.
    //
    // `drop` ends a value's life right now instead of at the end of the
    // function. Dropping the pipe closes it, which is how the server learns
    // there's no more input. (Java would call `close()`; in Rust, closing is
    // what happens when the owner goes away.)
    drop(to_server);
    // Wait up to 5 seconds for the server to finish. `&mut server_task`
    // lends the handle to `timeout` instead of giving it away, so we can
    // still use it below if time runs out.
    let mut server_task = server_task;
    let waited = tokio::time::timeout(Duration::from_secs(5), &mut server_task).await;
    if waited.is_err() {
        // Still running after 5 seconds: stop it. That closes its stdout,
        // which ends the server task's read loop, so this await is quick.
        let _ = server.kill().await;
        let _ = server_task.await;
    }
    // The stdout task ends once every sender is gone. The server task's
    // sender went when that task ended; this drops the last one.
    drop(to_client);
    let _ = stdout_task.await;
    Ok(())
}
