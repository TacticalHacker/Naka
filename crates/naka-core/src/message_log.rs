//! The message log: one JSON line for every message that passes through
//! Naka, so a run can be replayed later (see `replay.rs`).
//!
//! A line looks like this (wrapped here to fit):
//!
//! ```json
//! {"session":1766145600123,"at_ms":1766145601456,"direction":"blocked",
//!  "outcome":"denied","reason":"...","rule":"agent \"claude\" › ...",
//!  "server":"files","tool":"read_text_file",
//!  "message":{"jsonrpc":"2.0","id":3,"method":"tools/call",...}}
//! ```
//!
//! One JSON object per line ("JSON Lines") means we only ever add to the end
//! of the file, and a reader can go line by line without loading it whole.
//!
//! **The log holds everything**: file names, file contents, anything a tool
//! returns. It stays on your machine; don't share it or commit it.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::fs::{File, OpenOptions};
use tokio::io::AsyncWriteExt;

use crate::gate::Outcome;

/// Which way a message went.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Naka itself, at start-up: which agent it checks calls as, which
    /// config it read, and which servers it started. Written once per run.
    SessionStart,
    /// From the agent, forwarded to a server.
    AgentToServer,
    /// From a server, passed back to the agent.
    ServerToAgent,
    /// From the agent, stopped by Naka. Never reached a server.
    Blocked,
    /// Naka's own answer to the agent: to a blocked call, or to a message
    /// Naka handles itself, such as the start-up handshake or `tools/list`.
    NakaToAgent,
    /// From the agent, for Naka itself rather than any one server: the
    /// handshake, `tools/list`, notifications.
    AgentToNaka,
    /// From a server, kept by Naka rather than passed on: notifications,
    /// requests Naka doesn't pass on yet, answers nobody is waiting for.
    ServerToNaka,
    /// Naka asking the person, through the agent's app, whether a held
    /// call may run.
    ApprovalAsked,
    /// What came of that question: allowed, declined, or no answer.
    ApprovalAnswered,
}

/// What happened to a call that needed a person's OK.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Approval {
    /// The person allowed it, so Naka ran it.
    Allowed,
    /// The person said no, or closed the question.
    Declined,
    /// Nobody answered in time.
    NoAnswer,
    /// The agent cancelled the call, or its server stopped, before anyone
    /// answered.
    Withdrawn,
}

/// One line of the log.
///
/// The same struct is written by the proxy and read back by the replay
/// page. `Serialize` turns it into JSON, `Deserialize` turns JSON back into
/// it: Rust's version of `JSON.stringify` and `JSON.parse`, but checked
/// against the struct's types both ways.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    /// Which agent the message was for, in `naka serve` (HTTP), where
    /// several agents share one run. Left out over stdio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Which run of Naka this came from: the time that run started, in
    /// milliseconds since 1970. Every run adds to the same file, so this is
    /// how the replay page tells runs apart.
    pub session: u64,
    /// When the message passed through, in milliseconds since 1970
    /// (what JavaScript's `Date.now()` gives).
    pub at_ms: u64,
    pub direction: Direction,
    /// For blocked messages: what kind of refusal.
    // `skip_serializing_if` leaves the key out of the JSON when it's None,
    // instead of writing `"outcome":null`. `default` lets it be missing when
    // reading back. Together they keep lines short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// For blocked messages: why, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For tool calls: which part of naka.toml allowed or stopped it, such
    /// as `agent "claude" › allowed_tools`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// Which server (by its ID in naka.toml) the message went to or came
    /// from, such as `files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// For tool calls: the tool's own name on that server, such as
    /// `read_text_file` (the agent sees `files__read_text_file`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// For forwarded tool calls: the number Naka gave the call on its way
    /// to the server. The call and its answer share it, which is how the
    /// replay page pairs them up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<u64>,
    /// For held calls: what the person decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    /// The message itself. If it wasn't valid JSON, this holds the raw text
    /// as a JSON string, so nothing is lost.
    pub message: Value,
}

/// Milliseconds since 1970, like `Date.now()`.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        // Only fails if the clock is set before 1970. Then 0 is fine.
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Turns one line of MCP traffic into a JSON value: parsed if it's JSON,
/// otherwise kept as a plain string.
pub fn message_value(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|_| Value::String(line.to_string()))
}

/// One entry, before it's written: a message, which way it went, and the
/// extras that go with it. Most entries only set a few of the extras.
///
/// The gateway builds these and the proxy writes them, so the gateway never
/// touches the file and can be tested without one.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub direction: Direction,
    /// The message as one line of text, exactly as it passed through.
    pub line: String,
    pub outcome: Option<Outcome>,
    pub reason: Option<String>,
    pub rule: Option<String>,
    pub server: Option<String>,
    pub tool: Option<String>,
    pub call_id: Option<u64>,
    pub approval: Option<Approval>,
    /// The agent, in `naka serve`; set by the proxy, not the gateway.
    pub agent: Option<String>,
}

impl Record {
    /// A record with no extras. Set the ones you need afterwards:
    ///
    /// ```text
    /// let mut record = Record::new(Direction::AgentToServer, line);
    /// record.server = Some("files".to_string());
    /// ```
    ///
    /// `impl Into<String>` lets callers pass a `&str` or a `String`, and
    /// `into()` turns either into an owned String. Like an overload in Java,
    /// written once.
    pub fn new(direction: Direction, line: impl Into<String>) -> Record {
        Record {
            direction,
            line: line.into(),
            outcome: None,
            reason: None,
            rule: None,
            server: None,
            tool: None,
            call_id: None,
            approval: None,
            agent: None,
        }
    }
}

/// Adds entries to the log file.
pub struct LogWriter {
    file: File,
    session: u64,
}

impl LogWriter {
    /// Opens `path` for adding lines at the end, creating it if needed.
    pub async fn open(path: &Path, session: u64) -> std::io::Result<LogWriter> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?;
        Ok(LogWriter { file, session })
    }

    /// Writes one message as one line.
    pub async fn write(&mut self, record: &Record) -> std::io::Result<()> {
        // `clone` copies the strings out of the record: the entry needs its
        // own copies, and the caller keeps the record.
        let entry = LogEntry {
            agent: record.agent.clone(),
            session: self.session,
            at_ms: now_ms(),
            direction: record.direction,
            outcome: record.outcome,
            reason: record.reason.clone(),
            rule: record.rule.clone(),
            server: record.server.clone(),
            tool: record.tool.clone(),
            call_id: record.call_id,
            approval: record.approval,
            message: message_value(&record.line),
        };
        self.write_entry(&entry).await
    }

    /// Writes the `session_start` entry that opens a run. `servers` is one
    /// JSON object per server Naka started, made in `proxy.rs`.
    pub async fn write_start(
        &mut self,
        agent: &str,
        config: &Path,
        servers: &[Value],
    ) -> std::io::Result<()> {
        let message = serde_json::json!({
            "agent": agent,
            "config": config.display().to_string(),
            "servers": servers,
            // `env!` reads a value at compile time. Cargo sets this one to
            // the version in Cargo.toml.
            "naka_version": env!("CARGO_PKG_VERSION"),
        });
        let entry = LogEntry {
            agent: None,
            session: self.session,
            at_ms: now_ms(),
            direction: Direction::SessionStart,
            outcome: None,
            reason: None,
            rule: None,
            server: None,
            tool: None,
            call_id: None,
            approval: None,
            message,
        };
        self.write_entry(&entry).await
    }

    async fn write_entry(&mut self, entry: &LogEntry) -> std::io::Result<()> {
        // Turning our own struct into JSON can't fail, so `expect` is safe.
        let mut text = serde_json::to_string(entry).expect("a LogEntry is always valid JSON");
        text.push('\n');
        self.file.write_all(text.as_bytes()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_entry_round_trips_through_json() {
        let entry = LogEntry {
            agent: None,
            session: 1,
            at_ms: 2,
            direction: Direction::Blocked,
            outcome: Some(Outcome::Held),
            reason: Some("needs approval".to_string()),
            rule: Some(r#"agent "claude" › needs_approval"#.to_string()),
            server: Some("files".to_string()),
            tool: Some("write_file".to_string()),
            call_id: None,
            approval: None,
            message: message_value(r#"{"id":1}"#),
        };
        let text = serde_json::to_string(&entry).unwrap();
        assert!(text.contains(r#""direction":"blocked""#), "{text}");
        assert!(text.contains(r#""outcome":"held""#), "{text}");

        let back: LogEntry = serde_json::from_str(&text).unwrap();
        assert_eq!(back.direction, Direction::Blocked);
        assert_eq!(back.outcome, Some(Outcome::Held));
        assert_eq!(back.message["id"], 1);
    }

    #[test]
    fn a_forwarded_entry_leaves_out_empty_fields() {
        let entry = LogEntry {
            agent: None,
            session: 1,
            at_ms: 2,
            direction: Direction::AgentToServer,
            outcome: None,
            reason: None,
            rule: None,
            server: None,
            tool: None,
            call_id: None,
            approval: None,
            message: message_value("{}"),
        };
        let text = serde_json::to_string(&entry).unwrap();
        assert!(!text.contains("outcome"), "{text}");
        assert!(!text.contains("reason"), "{text}");
    }

    #[test]
    fn keeps_text_that_is_not_json() {
        assert_eq!(message_value("hello"), Value::String("hello".to_string()));
    }
}
