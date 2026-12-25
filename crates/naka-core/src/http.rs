//! `naka serve`: agents reach Naka over HTTP instead of starting it.
//!
//! ```text
//! agent "claude" ─┐  POST /mcp  (Authorization: Bearer <claude's key>)
//! agent "ci-bot" ─┼──────────────> Naka ──> the servers in naka.toml
//! agent "cursor" ─┘
//! ```
//!
//! This is MCP's "Streamable HTTP" transport, kept to what Naka needs:
//!
//! - Every message from an agent is one `POST /mcp` with one JSON-RPC
//!   message as the body.
//! - The key in `Authorization: Bearer ...` says which agent is calling.
//!   Each `[[agents]]` block with a `key_env` gets a key from that
//!   environment variable. A wrong or missing key gets `401`.
//! - `initialize` opens a session. Naka answers with an `Mcp-Session-Id`
//!   header, and the agent sends it back on every later request. A session
//!   belongs to the agent that opened it.
//! - Most requests get a plain JSON answer. A `tools/call` gets a
//!   `text/event-stream` (server-sent events) answer instead, so Naka can
//!   send an approval question first and the result after.
//! - Notifications and answers from the agent get `202 Accepted`.
//! - `DELETE /mcp` ends the session. `GET /mcp` isn't offered (`405`).
//!
//! This file only speaks HTTP. Everything about the calls themselves is
//! decided in the gateway, inside the same loop as stdio (`proxy.rs`).

use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

use crate::proxy::Event;

/// How long a plain request (not a tool call) may wait for its answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// One agent's key, read from the environment at start-up.
pub struct AgentKey {
    pub agent: String,
    pub key: String,
}

/// What every request handler shares. `Arc` (atomically reference counted)
/// is `Rc` for data shared between threads: axum may run handlers on any
/// of Tokio's threads. `Mutex` guards the one thing that changes.
struct Shared {
    events: mpsc::UnboundedSender<Event>,
    keys: Vec<AgentKey>,
    /// Open sessions, by the id the agent sends back: which agent owns it,
    /// and the loop's own number for it.
    sessions: Mutex<HashMap<String, (String, u64)>>,
}

/// Serves `/mcp` on `listener` until the program stops.
pub(crate) async fn serve(
    listener: TcpListener,
    keys: Vec<AgentKey>,
    events: mpsc::UnboundedSender<Event>,
) -> std::io::Result<()> {
    let shared = Arc::new(Shared {
        events,
        keys,
        sessions: Mutex::new(HashMap::new()),
    });
    let app = Router::new()
        .route("/mcp", post(on_post).delete(on_delete).get(on_get))
        .with_state(shared);
    axum::serve(listener, app).await
}

/// `GET /mcp` would open a stream for messages not tied to a request. Naka
/// sends none, so it says so, as the MCP spec allows.
async fn on_get() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn on_delete(State(shared): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    let agent = match check_request(&shared, &headers) {
        Ok(agent) => agent,
        Err(refused) => return refused,
    };
    let Some(token) = session_header(&headers) else {
        return plain(StatusCode::BAD_REQUEST, "missing Mcp-Session-Id");
    };
    // The lock is held only inside this block: `lock()` gives a guard that
    // unlocks when it goes out of scope, like try-with-resources in Java.
    let removed = {
        let mut sessions = lock(&shared.sessions);
        match sessions.get(&token) {
            Some((owner, _)) if *owner == agent => sessions.remove(&token),
            _ => None,
        }
    };
    match removed {
        Some((_, session)) => {
            let _ = shared.events.send(Event::CloseSession { session });
            StatusCode::NO_CONTENT.into_response()
        }
        None => plain(StatusCode::NOT_FOUND, "no such session"),
    }
}

async fn on_post(State(shared): State<Arc<Shared>>, headers: HeaderMap, body: String) -> Response {
    let agent = match check_request(&shared, &headers) {
        Ok(agent) => agent,
        Err(refused) => return refused,
    };
    // Naka still reads the message itself in the gateway; here we only need
    // its method and id, to know which kind of answer to give.
    let Ok(msg) = serde_json::from_str::<Value>(&body) else {
        let error = json!({ "jsonrpc": "2.0", "id": null,
            "error": { "code": -32700, "message": "Naka could not read this message as JSON" } });
        return json_response(StatusCode::BAD_REQUEST, &error.to_string(), None);
    };
    let method = msg["method"].as_str().unwrap_or("").to_string();
    let is_request = !msg["id"].is_null() && !method.is_empty();

    // Which session? `initialize` opens one; everything else names one.
    let (session, new_token) = match session_header(&headers) {
        None if method == "initialize" => {
            let (done, opened) = oneshot::channel();
            let open = Event::OpenSession {
                agent: agent.clone(),
                done,
            };
            if shared.events.send(open).is_err() {
                return plain(StatusCode::SERVICE_UNAVAILABLE, "Naka is stopping");
            }
            let Ok(session) = opened.await else {
                return plain(StatusCode::SERVICE_UNAVAILABLE, "Naka is stopping");
            };
            let token = new_session_token();
            lock(&shared.sessions).insert(token.clone(), (agent.clone(), session));
            (session, Some(token))
        }
        None => return plain(StatusCode::BAD_REQUEST, "missing Mcp-Session-Id"),
        Some(token) => {
            let found = lock(&shared.sessions).get(&token).cloned();
            match found {
                Some((owner, session)) if owner == agent => (session, None),
                // Someone else's session counts as no session: a key must
                // never reach another agent's calls.
                _ => return plain(StatusCode::NOT_FOUND, "no such session"),
            }
        }
    };

    // Notifications, and the agent's answers to Naka's questions.
    if !is_request {
        let event = Event::FromSession {
            session,
            line: body,
            reply: None,
        };
        let _ = shared.events.send(event);
        return StatusCode::ACCEPTED.into_response();
    }

    let (reply, mut answers) = mpsc::unbounded_channel();
    let event = Event::FromSession {
        session,
        line: body,
        reply: Some(reply),
    };
    if shared.events.send(event).is_err() {
        return plain(StatusCode::SERVICE_UNAVAILABLE, "Naka is stopping");
    }

    if method == "tools/call" {
        // A stream of events: maybe an approval question, then the result.
        let stream = EventStream {
            answers,
            finished: false,
        };
        let mut response = Response::new(Body::from_stream(stream));
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        return response;
    }

    match tokio::time::timeout(ANSWER_TIMEOUT, answers.recv()).await {
        Ok(Some(line)) => json_response(StatusCode::OK, &line, new_token),
        _ => plain(StatusCode::GATEWAY_TIMEOUT, "Naka did not answer in time"),
    }
}

/// Checks the request's origin and key. `Ok` is the calling agent's name.
fn check_request(shared: &Shared, headers: &HeaderMap) -> Result<String, Response> {
    // A web page in your browser could try to reach a Naka on your
    // computer (a "DNS rebinding" attack). Browsers always say where a
    // request comes from, and agents usually send no Origin at all, so
    // anything that isn't this computer is refused.
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin.to_str().unwrap_or("");
        let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"];
        let mut allowed = false;
        for start in local {
            if origin == start || origin.starts_with(&format!("{start}:")) {
                allowed = true;
            }
        }
        if !allowed {
            return Err(plain(
                StatusCode::FORBIDDEN,
                "requests from web pages are refused",
            ));
        }
    }
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("");
    for key in &shared.keys {
        if same_secret(given.as_bytes(), key.key.as_bytes()) {
            return Ok(key.agent.clone());
        }
    }
    let mut refused = plain(StatusCode::UNAUTHORIZED, "a valid agent key is needed");
    refused
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    Err(refused)
}

/// Compares two secrets without stopping at the first difference, so how
/// long the check takes doesn't give away how much of a guess was right.
fn same_secret(given: &[u8], expected: &[u8]) -> bool {
    if given.len() != expected.len() || expected.is_empty() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in given.iter().zip(expected) {
        difference |= a ^ b;
    }
    difference == 0
}

fn session_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string())
}

/// 128 random bits as hex, so a session id can't be guessed.
fn new_session_token() -> String {
    let mut bytes = [0u8; 16];
    // The operating system's random numbers. If even that fails, Naka
    // can't make safe ids, so stopping is right.
    getrandom::fill(&mut bytes).expect("the system can give random bytes");
    let mut token = String::new();
    for byte in bytes {
        token.push_str(&format!("{byte:02x}"));
    }
    token
}

/// Locks a mutex. If a thread panicked while holding it, the data is still
/// usable for us, so we take it anyway instead of panicking too.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn plain(status: StatusCode, text: &str) -> Response {
    (status, text.to_string()).into_response()
}

fn json_response(status: StatusCode, line: &str, session: Option<String>) -> Response {
    let mut response = (status, line.to_string()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Some(token) = session
        && let Ok(value) = HeaderValue::from_str(&token)
    {
        headers.insert("mcp-session-id", value);
    }
    response
}

/// The body of a `tools/call` answer: each line from the loop becomes one
/// server-sent event, and the stream ends after the call's result.
///
/// This implements `Stream`, the async version of an iterator (think of an
/// async iterable in JS). `poll_next` is asked "is there a next item yet?"
/// and answers `Ready(item)` or `Pending`; Tokio wakes the stream again when
/// the channel has something new.
struct EventStream {
    answers: mpsc::UnboundedReceiver<String>,
    finished: bool,
}

impl futures_core::Stream for EventStream {
    type Item = Result<Bytes, Infallible>;

    // `Pin<&mut Self>` promises the stream won't move in memory while it's
    // polled. It doesn't matter for this struct, so we just reach through.
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.finished {
            return Poll::Ready(None);
        }
        match self.answers.poll_recv(cx) {
            Poll::Ready(Some(line)) => {
                // An answer (no method) is the call's result: the last event.
                let is_answer = serde_json::from_str::<Value>(&line)
                    .map(|msg| msg.get("method").is_none())
                    .unwrap_or(true);
                if is_answer {
                    self.finished = true;
                }
                let event = format!("event: message\ndata: {line}\n\n");
                Poll::Ready(Some(Ok(Bytes::from(event))))
            }
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_must_match_exactly() {
        assert!(same_secret(b"abc123", b"abc123"));
        assert!(!same_secret(b"abc124", b"abc123"));
        assert!(!same_secret(b"abc", b"abc123"));
        assert!(!same_secret(b"", b""), "an empty key never matches");
    }

    #[test]
    fn session_tokens_are_long_and_different() {
        let a = new_session_token();
        let b = new_session_token();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
