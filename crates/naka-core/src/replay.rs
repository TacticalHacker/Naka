//! `naka replay`: a small local web page that shows what passed through Naka.
//!
//! Two parts:
//!
//! 1. [`build_replay`] reads the message log (see `message_log.rs`) and
//!    pairs each tool call with its answer, so the page can show one card
//!    per call: the tool, its arguments, whether Naka let it through, and
//!    what came back.
//! 2. [`serve`] runs a tiny web server on your own machine (127.0.0.1 only)
//!    with two addresses: `/` for the page and `/api/replay` for the data.
//!
//! The page itself is plain HTML, CSS and JavaScript in
//! `assets/replay.html`, built into the program with `include_str!`, so
//! there's no frontend build step and nothing extra to install.

use std::collections::HashMap;
use std::path::PathBuf;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;
use serde_json::Value;

use crate::gate::Outcome;
use crate::message_log::{Direction, LogEntry};

/// The whole page, pasted into the program at compile time. Change the
/// HTML file and rebuild to see changes.
const PAGE: &str = include_str!("../assets/replay.html");

/// Everything the page needs, sent to it as JSON.
#[derive(Debug, Serialize)]
pub struct Replay {
    /// Newest run first.
    pub sessions: Vec<Session>,
    /// Lines that weren't log entries, such as the plain-text lines older
    /// versions of Naka wrote. Skipped, but counted so you know.
    pub skipped_lines: usize,
}

/// One run of Naka, from start to finish.
#[derive(Debug, Serialize)]
pub struct Session {
    pub id: u64,
    pub events: Vec<Event>,
}

/// One thing on the timeline.
///
/// `tag = "kind"` makes serde write which case it is as a field, so the
/// page receives `{"kind": "call", "tool": ...}` or `{"kind": "message", ...}`.
/// That's exactly the tagged-union shape you'd write in TypeScript:
/// `type Event = { kind: "call", ... } | { kind: "message", ... }`.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// A tool call and, once it arrived, its answer.
    Call(Call),
    /// Any other message: the start-up handshake, tool lists, notifications.
    Message {
        at_ms: u64,
        direction: Direction,
        #[serde(skip_serializing_if = "Option::is_none")]
        outcome: Option<Outcome>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        message: Value,
    },
}

/// What happened to a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Forwarded to the server.
    Allowed,
    Denied,
    Held,
    /// Not a valid call, refused before any rule ran.
    Invalid,
}

/// One tool call, paired with its answer.
#[derive(Debug, Serialize)]
pub struct Call {
    pub at_ms: u64,
    pub tool: String,
    pub arguments: Value,
    pub status: Status,
    /// Why Naka stopped it, for anything but Allowed.
    pub reason: Option<String>,
    /// The full request, as the agent sent it.
    pub request: Value,
    /// The full answer, from the server or from Naka. None if none came back
    /// before the run ended.
    pub response: Option<Value>,
    /// When the answer arrived.
    pub response_at_ms: Option<u64>,
}

/// Reads the log text and builds the replay. Doesn't touch the disk, so
/// tests can hand it a string.
pub fn build_replay(log_text: &str) -> Replay {
    let mut sessions: Vec<Session> = Vec::new();
    // Calls still waiting for their answer, in the session being built:
    // request id -> where the call sits in that session's `events`.
    //
    // `HashMap` is Java's HashMap or a JS `Map`. The key is the id written
    // out as JSON text, so the number 1 and the string "1" stay different,
    // as JSON-RPC requires.
    let mut waiting: HashMap<String, usize> = HashMap::new();
    let mut skipped_lines = 0;

    for line in log_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        // `let ... else` again: parse the line, or count it and move on.
        let Ok(entry) = serde_json::from_str::<LogEntry>(line) else {
            skipped_lines += 1;
            continue;
        };

        // A new session number means a new run of Naka. Start a new group,
        // and forget calls that never got an answer in the old one.
        // `last()` returns an Option, and `map` reaches inside it: "the id of
        // the last session, if there is one".
        if sessions.last().map(|s| s.id) != Some(entry.session) {
            sessions.push(Session {
                id: entry.session,
                events: Vec::new(),
            });
            waiting.clear();
        }
        // We just made sure there's at least one session, so `expect` can't
        // fail here.
        let events = &mut sessions.last_mut().expect("a session exists").events;
        add_entry(events, &mut waiting, entry);
    }

    // Newest run first, so the latest is what you see when the page opens.
    sessions.reverse();
    Replay {
        sessions,
        skipped_lines,
    }
}

/// Adds one log entry to a session: either as a new call, as the answer to a
/// waiting call, or as a plain message.
fn add_entry(events: &mut Vec<Event>, waiting: &mut HashMap<String, usize>, entry: LogEntry) {
    let message = &entry.message;
    let id_key = message["id"].to_string();

    match entry.direction {
        // A message from the agent. If it's a tool call, start a card.
        Direction::AgentToServer | Direction::Blocked if message["method"] == "tools/call" => {
            let status = match (entry.direction, entry.outcome) {
                (Direction::AgentToServer, _) => Status::Allowed,
                (_, Some(Outcome::Held)) => Status::Held,
                (_, Some(Outcome::Invalid)) => Status::Invalid,
                _ => Status::Denied,
            };
            waiting.insert(id_key, events.len());
            events.push(Event::Call(Call {
                at_ms: entry.at_ms,
                // `unwrap_or` gives a fallback when the name is missing.
                tool: message["params"]["name"]
                    .as_str()
                    .unwrap_or("(no name)")
                    .to_string(),
                arguments: message["params"]["arguments"].clone(),
                status,
                reason: entry.reason.clone(),
                request: entry.message.clone(),
                response: None,
                response_at_ms: None,
            }));
        }
        // An answer from the server or from Naka. If a call is waiting for
        // this id, attach it there.
        Direction::ServerToAgent | Direction::NakaToAgent => {
            // `remove` both looks up and takes the id out of the map, so a
            // second answer with the same id can't land on the same card.
            // `&&` between two `if let`s (a "let chain") means: only if both
            // patterns match. The second one checks the slot really holds
            // a Call, without an `unwrap` that could crash.
            if let Some(index) = waiting.remove(&id_key)
                && let Some(Event::Call(call)) = events.get_mut(index)
            {
                call.response = Some(entry.message);
                call.response_at_ms = Some(entry.at_ms);
                return;
            }
            events.push(plain_message(entry));
        }
        _ => events.push(plain_message(entry)),
    }
}

fn plain_message(entry: LogEntry) -> Event {
    Event::Message {
        at_ms: entry.at_ms,
        direction: entry.direction,
        outcome: entry.outcome,
        reason: entry.reason,
        message: entry.message,
    }
}

/// Serves the replay page for the log at `log_path` on
/// `http://127.0.0.1:<port>` until you press Ctrl+C.
///
/// It listens on 127.0.0.1 only, so other machines on your network can't
/// open it. The log holds file names and contents, so keep it that way.
pub async fn serve(log_path: PathBuf, port: u16) -> std::io::Result<()> {
    // An axum `Router` maps addresses to handler functions, like an Express
    // app (`app.get("/", handler)`) or a Spring `@RestController`.
    // `with_state` hands every handler a copy of the log path.
    let app = Router::new()
        .route("/", get(page))
        .route("/api/replay", get(replay_data))
        .with_state(log_path);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!("Naka replay: open http://127.0.0.1:{port} (Ctrl+C to stop)");
    axum::serve(listener, app).await
}

/// `GET /`: the page.
///
/// A handler is just an async function. Its return type says what the
/// response is: `Html` sets the `text/html` header for us.
async fn page() -> Html<&'static str> {
    Html(PAGE)
}

/// What `/api/replay` sends: the replay, plus whether the log exists yet.
///
/// `#[serde(flatten)]` puts the replay's own fields (`sessions`,
/// `skipped_lines`) at the top level of the JSON, next to `log_path`, instead
/// of nesting them under a `replay` key. Like spreading an object in JS:
/// `{ logPath, logFound, ...replay }`.
#[derive(Debug, Serialize)]
struct ApiResponse {
    log_path: String,
    log_found: bool,
    #[serde(flatten)]
    replay: Replay,
}

/// `GET /api/replay`: the log, paired up and turned into JSON. Read fresh on
/// every request, so reloading the page shows new calls.
///
/// `State(log_path)` in the arguments is a *pattern*: axum hands us a
/// `State<PathBuf>`, and the pattern unpacks the PathBuf from it, the way
/// `const { body } = req` unpacks an object in JS. axum looks at each
/// argument's type to decide what to pass in, much like Spring's
/// `@PathVariable` or `@RequestBody`.
async fn replay_data(State(log_path): State<PathBuf>) -> Response {
    let shown_path = log_path.display().to_string();
    match tokio::fs::read_to_string(&log_path).await {
        // `Json(...)` turns any `Serialize` value into a JSON response.
        Ok(text) => Json(ApiResponse {
            log_path: shown_path,
            log_found: true,
            replay: build_replay(&text),
        })
        .into_response(),
        // No log yet isn't an error: Naka writes the file the first time an
        // agent starts it. Send an empty replay, and the page explains how
        // to make one. `if` after a pattern (a "match guard") adds a check:
        // this arm only matches when the error is "not found".
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Json(ApiResponse {
            log_path: shown_path,
            log_found: false,
            replay: build_replay(""),
        })
        .into_response(),
        // A tuple of (status code, body) is also a valid response.
        Err(e) => (
            StatusCode::NOT_FOUND,
            format!("could not read the log at {}: {e}", log_path.display()),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One log line, built the way the proxy writes them.
    fn line(session: u64, at: u64, direction: &str, extra: &str, message: &str) -> String {
        format!(
            r#"{{"session":{session},"at_ms":{at},"direction":"{direction}"{extra},"message":{message}}}"#
        )
    }

    #[test]
    fn pairs_an_allowed_call_with_its_result() {
        let log = [
            line(1, 10, "agent_to_server", "", r#"{"id":0,"method":"initialize"}"#),
            line(1, 11, "server_to_agent", "", r#"{"id":0,"result":{}}"#),
            line(
                1,
                20,
                "agent_to_server",
                "",
                r#"{"id":1,"method":"tools/call","params":{"name":"list_directory","arguments":{"path":"/w"}}}"#,
            ),
            line(1, 25, "server_to_agent", "", r#"{"id":1,"result":{"content":[]}}"#),
        ]
        .join("\n");

        let replay = build_replay(&log);
        assert_eq!(replay.sessions.len(), 1);
        let events = &replay.sessions[0].events;
        // initialize + its answer stay plain messages; the call is a card.
        assert_eq!(events.len(), 3);
        let Event::Call(call) = &events[2] else {
            panic!("expected a call, got {:?}", events[2]);
        };
        assert_eq!(call.tool, "list_directory");
        assert_eq!(call.status, Status::Allowed);
        assert_eq!(call.arguments["path"], "/w");
        assert_eq!(call.response_at_ms, Some(25));
    }

    #[test]
    fn marks_blocked_calls_and_attaches_nakas_answer() {
        let log = [
            line(
                1,
                10,
                "blocked",
                r#","outcome":"held","reason":"needs approval""#,
                r#"{"id":"a","method":"tools/call","params":{"name":"write_file"}}"#,
            ),
            line(
                1,
                10,
                "naka_to_agent",
                "",
                r#"{"id":"a","result":{"isError":true}}"#,
            ),
        ]
        .join("\n");

        let replay = build_replay(&log);
        let Event::Call(call) = &replay.sessions[0].events[0] else {
            panic!("expected a call");
        };
        assert_eq!(call.status, Status::Held);
        assert_eq!(call.reason.as_deref(), Some("needs approval"));
        assert!(call.response.is_some());
    }

    #[test]
    fn splits_runs_into_sessions_newest_first() {
        let log = [
            line(
                1,
                10,
                "agent_to_server",
                "",
                r#"{"id":0,"method":"initialize"}"#,
            ),
            line(
                2,
                50,
                "agent_to_server",
                "",
                r#"{"id":0,"method":"initialize"}"#,
            ),
        ]
        .join("\n");
        let replay = build_replay(&log);
        assert_eq!(replay.sessions.len(), 2);
        assert_eq!(replay.sessions[0].id, 2);
    }

    #[test]
    fn counts_lines_it_cannot_read() {
        let log = "client -> server: old plain-text line\n\nnot json either";
        let replay = build_replay(log);
        assert_eq!(replay.skipped_lines, 2);
        assert!(replay.sessions.is_empty());
    }

    #[test]
    fn number_and_string_ids_stay_apart() {
        let log = [
            line(
                1,
                10,
                "agent_to_server",
                "",
                r#"{"id":1,"method":"tools/call","params":{"name":"t"}}"#,
            ),
            // Answer with the string "1": not the same id, so not paired.
            line(1, 11, "server_to_agent", "", r#"{"id":"1","result":{}}"#),
        ]
        .join("\n");
        let replay = build_replay(&log);
        let Event::Call(call) = &replay.sessions[0].events[0] else {
            panic!("expected a call");
        };
        assert!(call.response.is_none());
        assert_eq!(replay.sessions[0].events.len(), 2);
    }
}
