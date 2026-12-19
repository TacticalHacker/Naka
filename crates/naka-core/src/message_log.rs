//! The message log: one JSON line for every message that passes through
//! Naka, so a run can be replayed later (see `replay.rs`).
//!
//! A line looks like this (wrapped here to fit):
//!
//! ```json
//! {"session":1766145600123,"at_ms":1766145601456,"direction":"blocked",
//!  "outcome":"denied","reason":"Naka denied this call: ...",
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
    /// From the agent, forwarded to the server.
    AgentToServer,
    /// From the server, passed back to the agent.
    ServerToAgent,
    /// From the agent, stopped by Naka. Never reached the server.
    Blocked,
    /// Naka's own answer to a blocked message.
    NakaToAgent,
}

/// One line of the log.
///
/// The same struct is written by the proxy and read back by the replay
/// page. `Serialize` turns it into JSON, `Deserialize` turns JSON back into
/// it: Rust's version of `JSON.stringify` and `JSON.parse`, but checked
/// against the struct's types both ways.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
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

/// Adds entries to the log file. One per task, so writers never share a
/// file handle.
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

    /// Writes one entry as one line.
    pub async fn write(
        &mut self,
        direction: Direction,
        line: &str,
        blocked: Option<(Outcome, &str)>,
    ) -> std::io::Result<()> {
        // `blocked.map(|(o, _)| o)` picks the first half of the pair if there
        // is one. Like `blocked?.[0]` in TS, but the result is still an
        // Option the compiler makes us handle.
        let entry = LogEntry {
            session: self.session,
            at_ms: now_ms(),
            direction,
            outcome: blocked.map(|(outcome, _)| outcome),
            reason: blocked.map(|(_, reason)| reason.to_string()),
            message: message_value(line),
        };
        // Turning our own struct into JSON can't fail, so `expect` is safe.
        let mut text = serde_json::to_string(&entry).expect("a LogEntry is always valid JSON");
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
            session: 1,
            at_ms: 2,
            direction: Direction::Blocked,
            outcome: Some(Outcome::Held),
            reason: Some("needs approval".to_string()),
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
            session: 1,
            at_ms: 2,
            direction: Direction::AgentToServer,
            outcome: None,
            reason: None,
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
