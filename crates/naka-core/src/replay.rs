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
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::NakaError;
use crate::gate::Outcome;
use crate::message_log::{Approval, Direction, LogEntry};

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
///
/// The `Option` fields answer "who was talking to whom" for the page's
/// header. Each is None until the log says so (and stays None for logs
/// written before Naka recorded it).
#[derive(Debug, Default, Serialize)]
pub struct Session {
    pub id: u64,
    /// The agent name Naka checked calls as, from naka.toml's `[[agents]]`.
    pub agent: Option<String>,
    /// The config file Naka read its rules from.
    pub config: Option<String>,
    /// The servers Naka started, from its start entry. Empty for logs
    /// written before Naka could run several servers.
    pub servers: Vec<ServerSummary>,
    /// Older logs only: the command Naka ran to start its one MCP server.
    pub server_command: Option<String>,
    /// The program on the agent side, from the MCP start-up handshake,
    /// such as `claude-code 2.1.0`.
    pub client: Option<String>,
    /// Older logs only: the one MCP server's own name for itself, from the
    /// same handshake, such as `secure-filesystem-server 0.2.0`.
    pub server: Option<String>,
    pub events: Vec<Event>,
}

/// One server Naka started, as its start entry describes it.
///
/// This struct both reads (`Deserialize`, from the log) and writes
/// (`Serialize`, to the page). `default` lets any field be missing.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSummary {
    /// The server ID from naka.toml, such as `files`.
    pub id: String,
    /// The command Naka ran to start it.
    pub command: String,
    /// The server's own name and version, if it gave one.
    pub server: Option<String>,
    /// How many tools it listed.
    pub tools: usize,
    /// Its box, such as `docker`, or None if it ran straight on the machine
    /// (or the log is from before Naka had sandboxes).
    pub sandbox: Option<String>,
    pub sandbox_image: Option<String>,
    /// `none` or `bridge`, for a boxed server.
    pub sandbox_network: Option<String>,
    /// The only folders the boxed server could see.
    pub sandbox_folders: Vec<String>,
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
    /// A tool call and, once it arrived, its answer. Boxed, like `Refused`
    /// in `gate.rs`: a call card is much bigger than a plain message, and an
    /// enum is as big as its biggest case.
    Call(Box<Call>),
    /// Any other message: the start-up handshake, tool lists, notifications.
    Message {
        at_ms: u64,
        direction: Direction,
        /// Which server it went to or came from, if any.
        #[serde(skip_serializing_if = "Option::is_none")]
        server: Option<String>,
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
    /// Which server the tool belongs to, such as `files`. None when Naka
    /// couldn't tell (an unknown tool) or for logs from before Naka knew.
    pub server: Option<String>,
    /// The tool's own name on that server, such as `read_text_file`.
    pub tool: String,
    pub arguments: Value,
    pub status: Status,
    /// Why Naka stopped it, for anything but Allowed.
    pub reason: Option<String>,
    /// Which part of naka.toml allowed or stopped it.
    pub rule: Option<String>,
    /// For an allowed call: the error the *server* sent back, if it refused
    /// or failed. Naka let it through; the server said no.
    pub server_error: Option<String>,
    /// The full request, as the agent sent it.
    pub request: Value,
    /// The full answer, from the server or from Naka. None if none came back
    /// before the run ended.
    pub response: Option<Value>,
    /// When the answer arrived.
    pub response_at_ms: Option<u64>,
    /// For a call that needed approval: when Naka asked the person, if the
    /// app could show the question.
    pub approval_asked_at_ms: Option<u64>,
    /// What the person decided, and when.
    pub approval: Option<Approval>,
    pub approval_at_ms: Option<u64>,
    /// Why it ended that way, such as "you declined it".
    pub approval_reason: Option<String>,
}

/// Reads the log text and builds the replay. Doesn't touch the disk, so
/// tests can hand it a string.
pub fn build_replay(log_text: &str) -> Replay {
    // Runs in the order the log first mentions them.
    let mut sessions: Vec<Session> = Vec::new();
    // Session number -> where that run sits in `sessions`. `HashMap` is
    // Java's HashMap or a JS `Map`.
    let mut position: HashMap<u64, usize> = HashMap::new();
    // Calls still waiting for their answer, one map per run, in the same
    // order as `sessions`: pairing key (see `pair_key`) -> where the call
    // sits in that run's `events`. Each run needs its own, because every
    // run numbers its calls from 1. The maps live here rather than in
    // `Session` so they don't end up in the JSON sent to the page.
    let mut waiting: Vec<HashMap<String, usize>> = Vec::new();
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

        // Each session number is one run of Naka. Runs that write to the
        // log at the same time mix their lines, so a line joins its run by
        // number, wherever that run's earlier lines were.
        //
        // `entry(id)` looks the key up once and gives back a slot that is
        // either filled or empty, like Java's `computeIfAbsent`. The closure
        // in `or_insert_with` runs only for a number we haven't seen: it
        // starts a new run and returns its position. `or_insert_with` hands
        // back a reference into the map; `*` copies the number out, so the
        // map isn't borrowed past this line. The closure can push to
        // `sessions` and `waiting` because it borrows only those two, not
        // `position`.
        let id = entry.session;
        let index = *position.entry(id).or_insert_with(|| {
            // `..Session::default()` fills every field we don't name with its
            // default: None for the Options, an empty Vec for events.
            sessions.push(Session {
                id,
                ..Session::default()
            });
            waiting.push(HashMap::new());
            sessions.len() - 1
        });
        add_entry(&mut sessions[index], &mut waiting[index], entry);
    }

    // Newest run first, so the latest is what you see when the page opens.
    sessions.reverse();
    Replay {
        sessions,
        skipped_lines,
    }
}

/// Adds one log entry to a session: either as a new call, as the answer to a
/// waiting call, or as a plain message. Along the way, picks up who is
/// talking: the agent and config from Naka's start entry, and the client's
/// and server's names from the MCP handshake.
fn add_entry(session: &mut Session, waiting: &mut HashMap<String, usize>, entry: LogEntry) {
    let message = &entry.message;
    let key = pair_key(&entry);

    // `name_and_version` returns an Option; `or` keeps what we already had
    // if this message doesn't carry the name. Like `a ?? b` in TS, but
    // reading right to left: new value if there is one, else the old.
    session.client = name_and_version(&message["params"]["clientInfo"]).or(session.client.take());
    // Only an answer straight from a server names that server. (Since Naka
    // runs several servers, it answers the agent's handshake itself, as
    // "naka", and each server's name is in the start entry instead.)
    if entry.direction == Direction::ServerToAgent {
        session.server =
            name_and_version(&message["result"]["serverInfo"]).or(session.server.take());
    }

    let events = &mut session.events;
    match entry.direction {
        Direction::SessionStart => {
            session.agent = message["agent"].as_str().map(str::to_string);
            session.config = message["config"].as_str().map(str::to_string);
            // `from_value` reads JSON we already parsed into a struct, the
            // same way `from_str` reads text. A missing or odd list just
            // gives an empty one.
            session.servers =
                serde_json::from_value(message["servers"].clone()).unwrap_or_default();
            // The command is a JSON list; join it back into one line.
            session.server_command = message["server_command"].as_array().map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        }
        // A held call the person allowed, now going to its server. It already
        // has a card: mark it allowed and keep waiting for the answer.
        Direction::AgentToServer if entry.call_id.is_some() && waiting.contains_key(&key) => {
            if let Some(call) = waiting_call(events, waiting, &key) {
                call.status = Status::Allowed;
                call.rule = entry.rule;
            }
        }
        // Naka asking the person about a held call, or what came of it.
        Direction::ApprovalAsked | Direction::ApprovalAnswered if waiting.contains_key(&key) => {
            if let Some(call) = waiting_call(events, waiting, &key) {
                if entry.direction == Direction::ApprovalAsked {
                    call.approval_asked_at_ms = Some(entry.at_ms);
                } else {
                    call.approval = entry.approval;
                    call.approval_at_ms = Some(entry.at_ms);
                    call.approval_reason = entry.reason;
                }
            }
        }
        // A message from the agent. If it's a tool call, start a card.
        Direction::AgentToServer | Direction::Blocked if message["method"] == "tools/call" => {
            let status = match (entry.direction, entry.outcome) {
                (Direction::AgentToServer, _) => Status::Allowed,
                (_, Some(Outcome::Held)) => Status::Held,
                (_, Some(Outcome::Invalid)) => Status::Invalid,
                _ => Status::Denied,
            };
            waiting.insert(key, events.len());
            // The tool's own name, if Naka logged it; otherwise the name the
            // agent used. `unwrap_or` gives a fallback when both are missing.
            let tool = match &entry.tool {
                Some(tool) => tool.clone(),
                None => message["params"]["name"]
                    .as_str()
                    .unwrap_or("(no name)")
                    .to_string(),
            };
            events.push(Event::Call(Box::new(Call {
                at_ms: entry.at_ms,
                server: entry.server.clone(),
                tool,
                arguments: message["params"]["arguments"].clone(),
                status,
                reason: entry.reason.clone(),
                rule: entry.rule.clone(),
                server_error: None,
                request: entry.message.clone(),
                response: None,
                response_at_ms: None,
                approval_asked_at_ms: None,
                approval: None,
                approval_at_ms: None,
                approval_reason: None,
            })));
        }
        // An answer from the server or from Naka. If a call is waiting for
        // this id, attach it there.
        Direction::ServerToAgent | Direction::NakaToAgent => {
            // `remove` both looks up and takes the id out of the map, so a
            // second answer with the same id can't land on the same card.
            // `&&` between two `if let`s (a "let chain") means: only if both
            // patterns match. The second one checks the slot really holds
            // a Call, without an `unwrap` that could crash.
            if let Some(index) = waiting.remove(&key)
                && let Some(Event::Call(call)) = events.get_mut(index)
            {
                // Only the server can send a *server* error. Naka's own
                // answers to blocked calls are explained by `reason`.
                if entry.direction == Direction::ServerToAgent {
                    call.server_error = error_text(&entry.message);
                }
                call.response = Some(entry.message);
                call.response_at_ms = Some(entry.at_ms);
                return;
            }
            events.push(plain_message(entry));
        }
        _ => events.push(plain_message(entry)),
    }
}

/// The card still waiting under `key`, to change it in place.
///
/// The `'a` says the card we hand back is borrowed from `events`: it can't
/// outlive the list it sits in. Rust can't work that out alone here, since
/// two references come in, so we name which one the result borrows from.
fn waiting_call<'a>(
    events: &'a mut [Event],
    waiting: &HashMap<String, usize>,
    key: &str,
) -> Option<&'a mut Call> {
    let index = *waiting.get(key)?;
    match events.get_mut(index) {
        // `as_mut` lends the Call out of its Box.
        Some(Event::Call(call)) => Some(call.as_mut()),
        _ => None,
    }
}

/// What pairs a call with its answer.
///
/// A call Naka forwarded carries Naka's own call number, and so does its
/// answer. That's the reliable way to pair them: two servers can't mix up
/// Naka's numbers, while the agent may reuse its ids. Calls Naka answered
/// itself, and logs from before call numbers, pair by the message id
/// instead, written out as JSON so the number 1 and the string "1" stay
/// different, as JSON-RPC requires.
fn pair_key(entry: &LogEntry) -> String {
    match entry.call_id {
        Some(call_id) => format!("call {call_id}"),
        None => format!("id {}", entry.message["id"]),
    }
}

/// "name version" from an MCP `clientInfo` or `serverInfo` object, or None
/// if `info` isn't one.
fn name_and_version(info: &Value) -> Option<String> {
    let name = info["name"].as_str()?;
    Some(match info["version"].as_str() {
        Some(version) => format!("{name} {version}"),
        None => name.to_string(),
    })
}

/// The error inside a server's answer, if it is one: either a JSON-RPC
/// `error`, or a tool result marked `isError` (then its text).
fn error_text(response: &Value) -> Option<String> {
    if let Some(message) = response["error"]["message"].as_str() {
        return Some(message.to_string());
    }
    if response["result"]["isError"] != true {
        return None;
    }
    let text: Vec<&str> = response["result"]["content"]
        .as_array()?
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect();
    Some(text.join("\n"))
}

fn plain_message(entry: LogEntry) -> Event {
    Event::Message {
        at_ms: entry.at_ms,
        direction: entry.direction,
        server: entry.server,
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
pub async fn serve(log_path: PathBuf, port: u16) -> Result<(), NakaError> {
    // An axum `Router` maps addresses to handler functions, like an Express
    // app (`app.get("/", handler)`) or a Spring `@RestController`.
    // `with_state` hands every handler a copy of the log path.
    let app = Router::new()
        .route("/", get(page))
        .route("/api/replay", get(replay_data))
        .with_state(log_path);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!("Naka replay: open http://127.0.0.1:{port} (Ctrl+C to stop)");
    axum::serve(listener, app).await?;
    Ok(())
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
    fn learns_who_is_talking_and_why() {
        let log = [
            line(
                1,
                1,
                "session_start",
                "",
                r#"{"agent":"claude","config":"/w/naka.toml","server_command":["npx","server-filesystem"]}"#,
            ),
            line(
                1,
                2,
                "agent_to_server",
                "",
                r#"{"id":0,"method":"initialize","params":{"clientInfo":{"name":"claude-code","version":"2.1"}}}"#,
            ),
            line(
                1,
                3,
                "server_to_agent",
                "",
                r#"{"id":0,"result":{"serverInfo":{"name":"fs-server","version":"0.2"}}}"#,
            ),
            line(
                1,
                4,
                "agent_to_server",
                r#","rule":"agent \"claude\" › allowed_tools""#,
                r#"{"id":1,"method":"tools/call","params":{"name":"read_text_file"}}"#,
            ),
            line(
                1,
                5,
                "server_to_agent",
                "",
                r#"{"id":1,"result":{"isError":true,"content":[{"type":"text","text":"Access denied"}]}}"#,
            ),
        ]
        .join("\n");

        let replay = build_replay(&log);
        let session = &replay.sessions[0];
        assert_eq!(session.agent.as_deref(), Some("claude"));
        assert_eq!(session.config.as_deref(), Some("/w/naka.toml"));
        assert_eq!(
            session.server_command.as_deref(),
            Some("npx server-filesystem")
        );
        assert_eq!(session.client.as_deref(), Some("claude-code 2.1"));
        assert_eq!(session.server.as_deref(), Some("fs-server 0.2"));
        // The start entry isn't an event on the timeline.
        assert_eq!(session.events.len(), 3);

        let Event::Call(call) = &session.events[2] else {
            panic!("expected a call");
        };
        assert_eq!(
            call.rule.as_deref(),
            Some(r#"agent "claude" › allowed_tools"#)
        );
        // Naka allowed it, but the server refused.
        assert_eq!(call.status, Status::Allowed);
        assert_eq!(call.server_error.as_deref(), Some("Access denied"));
    }

    #[test]
    fn names_the_server_on_each_card() {
        let log = [
            line(
                1,
                1,
                "session_start",
                "",
                r#"{"agent":"claude","servers":[{"id":"files","command":"docker run fs","server":"fs 1.0","tools":14,"sandbox":"docker","sandbox_image":"naka-files","sandbox_network":"none","sandbox_folders":["/work"]},{"id":"memory","command":"npx mem","server":null,"tools":9,"sandbox":null}]}"#,
            ),
            // The agent reuses id 1 for calls to two servers. Naka's call
            // numbers keep the answers apart, even when they arrive in the
            // other order.
            line(
                1,
                2,
                "agent_to_server",
                r#","server":"files","tool":"read_text_file","call_id":1"#,
                r#"{"id":1,"method":"tools/call","params":{"name":"files__read_text_file"}}"#,
            ),
            line(
                1,
                3,
                "agent_to_server",
                r#","server":"memory","tool":"read_graph","call_id":2"#,
                r#"{"id":1,"method":"tools/call","params":{"name":"memory__read_graph"}}"#,
            ),
            line(
                1,
                4,
                "server_to_agent",
                r#","server":"memory","call_id":2"#,
                r#"{"id":1,"result":{"content":[]}}"#,
            ),
            line(
                1,
                5,
                "server_to_agent",
                r#","server":"files","call_id":1"#,
                r#"{"id":1,"result":{"content":[]}}"#,
            ),
        ]
        .join("\n");

        let replay = build_replay(&log);
        let session = &replay.sessions[0];
        assert_eq!(session.servers.len(), 2);
        assert_eq!(session.servers[0].id, "files");
        assert_eq!(session.servers[0].tools, 14);
        // The start entry says which server ran in a box.
        assert_eq!(session.servers[0].sandbox.as_deref(), Some("docker"));
        assert_eq!(session.servers[0].sandbox_folders, ["/work"]);
        assert_eq!(session.servers[1].sandbox, None);
        assert_eq!(session.events.len(), 2);

        let Event::Call(files) = &session.events[0] else {
            panic!("expected a call");
        };
        assert_eq!(files.server.as_deref(), Some("files"));
        assert_eq!(files.tool, "read_text_file");
        assert_eq!(files.response_at_ms, Some(5));

        let Event::Call(memory) = &session.events[1] else {
            panic!("expected a call");
        };
        assert_eq!(memory.server.as_deref(), Some("memory"));
        assert_eq!(memory.response_at_ms, Some(4));
    }

    #[test]
    fn follows_a_held_call_through_its_approval() {
        let log = [
            line(
                1,
                10,
                "blocked",
                r#","outcome":"held","reason":"waiting for your OK","rule":"agent \"claude\" › needs_approval","server":"memory","tool":"create_entities","call_id":1"#,
                r#"{"id":5,"method":"tools/call","params":{"name":"memory__create_entities"}}"#,
            ),
            line(
                1,
                11,
                "approval_asked",
                r#","server":"memory","call_id":1"#,
                r#"{"id":"naka-approval-1","method":"elicitation/create"}"#,
            ),
            line(
                1,
                4000,
                "approval_answered",
                r#","approval":"allowed","server":"memory","call_id":1"#,
                r#"{"id":"naka-approval-1","result":{"action":"accept"}}"#,
            ),
            line(
                1,
                4001,
                "agent_to_server",
                r#","rule":"agent \"claude\" › needs_approval, allowed by you","server":"memory","tool":"create_entities","call_id":1"#,
                r#"{"id":5,"method":"tools/call","params":{"name":"memory__create_entities"}}"#,
            ),
            line(
                1,
                4020,
                "server_to_agent",
                r#","server":"memory","call_id":1"#,
                r#"{"id":5,"result":{"content":[]}}"#,
            ),
        ]
        .join("\n");

        let replay = build_replay(&log);
        let events = &replay.sessions[0].events;
        // One card for the whole story, no loose messages.
        assert_eq!(events.len(), 1);
        let Event::Call(call) = &events[0] else {
            panic!("expected a call");
        };
        assert_eq!(call.status, Status::Allowed);
        assert_eq!(call.approval, Some(Approval::Allowed));
        assert_eq!(call.approval_asked_at_ms, Some(11));
        assert_eq!(call.approval_at_ms, Some(4000));
        assert!(call.rule.as_deref().unwrap().contains("allowed by you"));
        assert_eq!(call.response_at_ms, Some(4020));
    }

    #[test]
    fn keeps_interleaved_runs_apart() {
        // Two runs of Naka writing to the same log at once: run 100 starts
        // and makes a call, run 200 starts and makes its own call 1, then
        // run 100's answer arrives.
        let log = [
            line(
                100,
                1,
                "session_start",
                "",
                r#"{"agent":"claude","servers":[{"id":"files","command":"npx fs","tools":14},{"id":"memory","command":"npx mem","tools":9}]}"#,
            ),
            line(
                100,
                2,
                "agent_to_naka",
                "",
                r#"{"id":0,"method":"initialize","params":{"clientInfo":{"name":"claude-code","version":"2.1"}}}"#,
            ),
            line(100, 3, "naka_to_agent", "", r#"{"id":0,"result":{}}"#),
            line(
                100,
                4,
                "agent_to_server",
                r#","server":"files","tool":"list_directory","call_id":1"#,
                r#"{"id":2,"method":"tools/call","params":{"name":"files__list_directory"}}"#,
            ),
            line(
                200,
                5,
                "session_start",
                "",
                r#"{"agent":"reviewer","servers":[{"id":"memory","command":"npx mem","tools":9}]}"#,
            ),
            line(
                200,
                6,
                "agent_to_naka",
                "",
                r#"{"id":0,"method":"initialize"}"#,
            ),
            line(200, 7, "naka_to_agent", "", r#"{"id":0,"result":{}}"#),
            // One more message than run 100 sent, so run 200's call sits at
            // a different place in its events than run 100's call does. A
            // map shared by both runs would then send run 100's answer to
            // the wrong place.
            line(
                200,
                8,
                "agent_to_naka",
                "",
                r#"{"method":"notifications/initialized"}"#,
            ),
            // Run 200 numbers its calls from 1 too. This one gets no answer.
            line(
                200,
                9,
                "agent_to_server",
                r#","server":"memory","tool":"read_graph","call_id":1"#,
                r#"{"id":2,"method":"tools/call","params":{"name":"memory__read_graph"}}"#,
            ),
            // Run 100's answer, after run 200's lines.
            line(
                100,
                10,
                "server_to_agent",
                r#","server":"files","call_id":1"#,
                r#"{"id":2,"result":{"content":[]}}"#,
            ),
        ]
        .join("\n");

        let replay = build_replay(&log);
        // One session per run, newest first.
        let ids: Vec<u64> = replay.sessions.iter().map(|s| s.id).collect();
        assert_eq!(ids, [200, 100]);

        // Every tool call in a session, skipping plain messages.
        fn calls(session: &Session) -> Vec<&Call> {
            session
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Call(call) => Some(call.as_ref()),
                    Event::Message { .. } => None,
                })
                .collect()
        }

        let first = &replay.sessions[1];
        assert_eq!(first.agent.as_deref(), Some("claude"));
        let servers: Vec<&str> = first.servers.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(servers, ["files", "memory"]);
        assert_eq!(first.client.as_deref(), Some("claude-code 2.1"));
        let first_calls = calls(first);
        assert_eq!(first_calls.len(), 1);
        assert_eq!(first_calls[0].tool, "list_directory");
        assert_eq!(first_calls[0].response_at_ms, Some(10));

        let second = &replay.sessions[0];
        assert_eq!(second.agent.as_deref(), Some("reviewer"));
        assert_eq!(second.servers.len(), 1);
        let second_calls = calls(second);
        assert_eq!(second_calls.len(), 1);
        assert_eq!(second_calls[0].tool, "read_graph");
        // Run 100's answer didn't land on run 200's call 1.
        assert!(second_calls[0].response.is_none());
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
