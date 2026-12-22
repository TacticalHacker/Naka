//! The gateway: what Naka does with each message, now that it sits in front
//! of several servers at once.
//!
//! ```text
//!                        ┌─> server "files"
//! agent <──> Naka ───────┤
//!                        └─> server "memory"
//! ```
//!
//! To the agent, Naka looks like one MCP server with every tool from every
//! server. So Naka answers the start-up handshake and `tools/list` itself,
//! and sends each tool call to the one server that owns the tool.
//!
//! Like `gate.rs`, this file does no reading or writing. Each method takes
//! one message and returns a list of [`Step`]s: "send this to the agent",
//! "send this to server X", "log this". `proxy.rs` carries the steps out.
//! That keeps every decision here testable with plain strings, no processes
//! or pipes needed.

use std::collections::{BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::gate::{
    INVALID_REQUEST, METHOD_NOT_FOUND, Outcome, judge_call, read_message, rpc_error_reply,
    tool_error_reply,
};
use crate::message_log::{Direction, Record};
use crate::policy::AgentRule;
use crate::router::ToolTable;

/// MCP versions Naka knows. Naka only relies on parts that are the same in
/// all of them (the handshake, `tools/list`, `tools/call`).
const KNOWN_PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// One thing for the proxy to do.
///
/// An enum whose cases carry different data, like a TypeScript union:
/// `{ kind: "toAgent", line } | { kind: "toServer", server, line } | ...`.
/// `match` in the proxy has to handle every case, or it won't compile.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Write this line to the agent.
    ToAgent(String),
    /// Write this line to one server.
    ToServer { server: String, line: String },
    /// Write this entry to the message log.
    Log(Record),
}

/// A tool call that went to a server and hasn't been answered yet.
#[derive(Debug)]
struct Pending {
    /// The id the agent gave the call. The answer must go back with it.
    agent_id: Value,
    server: String,
    tool: String,
}

/// Everything Naka needs to remember while a session runs.
///
/// It gets what it needs through [`Gateway::new`] rather than reading the
/// config or starting servers itself (dependency injection, the way you'd
/// pass collaborators into a Spring bean's constructor). Tests can then
/// build one from a few lines of JSON.
pub struct Gateway {
    tools: ToolTable,
    rules: Vec<AgentRule>,
    agent: String,
    /// The number the next forwarded call gets. Each server sees Naka's
    /// numbers, never the agent's ids, so two calls can't clash.
    next_call_id: u64,
    /// Calls waiting for an answer, by Naka's call number.
    ///
    /// `HashMap` (like Java's HashMap or a JS `Map`) is right here: we only
    /// ever look up one number at a time and don't care about order.
    pending: HashMap<u64, Pending>,
    /// Servers whose process has ended.
    stopped: BTreeSet<String>,
}

impl Gateway {
    pub fn new(tools: ToolTable, rules: Vec<AgentRule>, agent: &str) -> Gateway {
        Gateway {
            tools,
            rules,
            agent: agent.to_string(),
            next_call_id: 1,
            pending: HashMap::new(),
            stopped: BTreeSet::new(),
        }
    }

    /// Handles one line from the agent.
    pub fn from_agent(&mut self, line: &str) -> Vec<Step> {
        // Real clients don't send empty lines, but stray newlines happen.
        if line.trim().is_empty() {
            return Vec::new();
        }
        let msg = match read_message(line) {
            Ok(msg) => msg,
            Err(refusal) => {
                // `*` takes the Refusal out of its Box, so we can move its
                // fields into the log record.
                let refusal = *refusal;
                let mut blocked = Record::new(Direction::Blocked, line);
                blocked.outcome = Some(refusal.outcome);
                blocked.reason = Some(refusal.reason);
                return answer(blocked, refusal.reply);
            }
        };

        let id = msg["id"].clone();
        // `as_str` gives Option<&str>; `unwrap_or("")` turns "no method"
        // into an empty string, so the match below can handle it as a case.
        let method = msg["method"].as_str().unwrap_or("");
        let is_request = !id.is_null();

        match method {
            "tools/call" if is_request => self.call_tool(line, &msg),
            "initialize" if is_request => {
                let reply = initialize_reply(&id, &msg["params"]["protocolVersion"]);
                answer(Record::new(Direction::AgentToNaka, line), reply)
            }
            "tools/list" if is_request => {
                let reply = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "tools": self.tools.listing() }
                })
                .to_string();
                answer(Record::new(Direction::AgentToNaka, line), reply)
            }
            "ping" if is_request => {
                let reply = json!({ "jsonrpc": "2.0", "id": id, "result": {} }).to_string();
                answer(Record::new(Direction::AgentToNaka, line), reply)
            }
            // A request Naka doesn't handle (yet): say so, the standard way.
            _ if is_request && !method.is_empty() => {
                let text = format!("Naka does not handle {method}");
                let reply = rpc_error_reply(&id, METHOD_NOT_FOUND, &text);
                answer(Record::new(Direction::AgentToNaka, line), reply)
            }
            // A request with no method at all isn't valid JSON-RPC.
            _ if is_request && msg.get("result").is_none() && msg.get("error").is_none() => {
                let mut blocked = Record::new(Direction::Blocked, line);
                blocked.outcome = Some(Outcome::Invalid);
                blocked.reason = Some("message has an id but no method".to_string());
                let reply = rpc_error_reply(&id, INVALID_REQUEST, "message has no method");
                answer(blocked, reply)
            }
            // Notifications (no id), and answers to requests (Naka never
            // sends the agent any): nothing to send back, only log it.
            _ => vec![Step::Log(Record::new(Direction::AgentToNaka, line))],
        }
    }

    /// Judges a tool call, then sends it to its server or refuses it.
    fn call_tool(&mut self, line: &str, msg: &Value) -> Vec<Step> {
        let pass = match judge_call(msg, &self.tools, &self.rules, &self.agent) {
            Ok(pass) => pass,
            Err(refusal) => {
                let refusal = *refusal;
                let mut blocked = Record::new(Direction::Blocked, line);
                blocked.outcome = Some(refusal.outcome);
                blocked.reason = Some(refusal.reason);
                blocked.rule = refusal.rule;
                // `if let` with a struct: take the route apart, if there is
                // one, so the card can still say which server it was for.
                if let Some(route) = refusal.route {
                    blocked.server = Some(route.server);
                    blocked.tool = Some(route.tool);
                }
                return answer(blocked, refusal.reply);
            }
        };
        let server = pass.route.server;
        let tool = pass.route.tool;

        // The rules said yes, but the server may have stopped since.
        if self.stopped.contains(&server) {
            let reason = format!("server {server} has stopped");
            let mut blocked = Record::new(Direction::Blocked, line);
            blocked.outcome = Some(Outcome::Invalid);
            blocked.reason = Some(reason.clone());
            blocked.rule = Some(pass.rule);
            blocked.server = Some(server);
            blocked.tool = Some(tool);
            let reply = tool_error_reply(
                &msg["id"],
                &format!("Naka could not run this call: {reason}"),
            );
            return answer(blocked, reply);
        }

        let call_id = self.next_call_id;
        self.next_call_id += 1;

        // What the server gets: the same message, with Naka's call number in
        // place of the agent's id, and the tool's own name in place of
        // `files__read_text_file`. `clone` copies the JSON so we can change it.
        let mut forwarded = msg.clone();
        forwarded["id"] = json!(call_id);
        forwarded["params"]["name"] = json!(tool);

        let mut record = Record::new(Direction::AgentToServer, line);
        record.rule = Some(pass.rule);
        record.server = Some(server.clone());
        record.tool = Some(tool.clone());
        record.call_id = Some(call_id);

        self.pending.insert(
            call_id,
            Pending {
                agent_id: msg["id"].clone(),
                server: server.clone(),
                tool,
            },
        );
        vec![
            Step::Log(record),
            Step::ToServer {
                server,
                line: forwarded.to_string(),
            },
        ]
    }

    /// Handles one line from a server.
    pub fn from_server(&mut self, server: &str, line: &str) -> Vec<Step> {
        if line.trim().is_empty() {
            return Vec::new();
        }
        let mut kept = Record::new(Direction::ServerToNaka, line);
        kept.server = Some(server.to_string());

        // A server line that isn't JSON can't be answered or passed on.
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            kept.reason = Some("not JSON, so Naka dropped it".to_string());
            return vec![Step::Log(kept)];
        };

        // A message with a method is the server asking or telling something.
        if let Some(method) = msg["method"].as_str() {
            // A request (it has an id): the server wants the agent's help,
            // for example to ask the user a question. Naka doesn't pass
            // those on yet, so it says no right away instead of leaving
            // the server waiting.
            if !msg["id"].is_null() {
                kept.reason = Some(format!("Naka does not pass on {method} requests yet"));
                let text = format!("Naka does not pass on {method} requests");
                let reply = rpc_error_reply(&msg["id"], METHOD_NOT_FOUND, &text);
                return vec![
                    Step::Log(kept),
                    Step::ToServer {
                        server: server.to_string(),
                        line: reply,
                    },
                ];
            }
            // A notification, such as a progress update. Kept in the log only.
            return vec![Step::Log(kept)];
        }

        // Otherwise it's an answer. Which call is it for? Naka's call numbers
        // are whole numbers, so anything else isn't one of ours.
        let pending = match msg["id"].as_u64() {
            Some(call_id) => self.pending.remove(&call_id).map(|p| (call_id, p)),
            None => None,
        };
        let Some((call_id, pending)) = pending else {
            kept.reason = Some("an answer to a call Naka isn't waiting for".to_string());
            return vec![Step::Log(kept)];
        };
        if pending.server != server {
            // Another server answered with this number. Put the call back
            // for the right server, and drop this answer.
            self.pending.insert(call_id, pending);
            kept.reason = Some("an answer to a call sent to another server".to_string());
            return vec![Step::Log(kept)];
        }

        // Swap Naka's call number back for the agent's own id.
        let mut reply = msg;
        reply["id"] = pending.agent_id;
        let reply = reply.to_string();

        let mut record = Record::new(Direction::ServerToAgent, reply.clone());
        record.server = Some(server.to_string());
        record.tool = Some(pending.tool);
        record.call_id = Some(call_id);
        vec![Step::Log(record), Step::ToAgent(reply)]
    }

    /// Whether any forwarded call is still waiting for its answer.
    pub fn has_waiting_calls(&self) -> bool {
        !self.pending.is_empty()
    }

    /// A server's process has ended: every call still waiting on it gets an
    /// error, so the agent isn't left waiting forever.
    pub fn server_closed(&mut self, server: &str) -> Vec<Step> {
        self.stopped.insert(server.to_string());

        // Find this server's calls first, then answer them. We can't remove
        // from the map while walking over it: the borrow checker stops that,
        // where Java would throw ConcurrentModificationException at run time.
        let mut call_ids = Vec::new();
        for (call_id, pending) in &self.pending {
            if pending.server == server {
                call_ids.push(*call_id);
            }
        }
        // Oldest call first, so the log reads in order.
        call_ids.sort();

        let mut steps = Vec::new();
        for call_id in call_ids {
            let Some(pending) = self.pending.remove(&call_id) else {
                continue;
            };
            let text = format!("Naka could not finish this call: server {server} stopped");
            let reply = tool_error_reply(&pending.agent_id, &text);
            let mut record = Record::new(Direction::NakaToAgent, reply.clone());
            record.server = Some(server.to_string());
            record.tool = Some(pending.tool);
            record.call_id = Some(call_id);
            record.reason = Some(format!("server {server} stopped before answering"));
            steps.push(Step::Log(record));
            steps.push(Step::ToAgent(reply));
        }
        steps
    }
}

/// Steps for a message Naka answers itself: log what came in, log the
/// answer, send the answer.
fn answer(incoming: Record, reply: String) -> Vec<Step> {
    vec![
        Step::Log(incoming),
        Step::Log(Record::new(Direction::NakaToAgent, reply.clone())),
        Step::ToAgent(reply),
    ]
}

/// Naka's side of the MCP handshake: "I'm a server with tools."
///
/// The agent proposes a protocol version. If Naka knows it, Naka agrees to
/// it; otherwise Naka offers the newest one it knows, and the agent decides.
fn initialize_reply(id: &Value, asked_version: &Value) -> String {
    let newest = KNOWN_PROTOCOL_VERSIONS[KNOWN_PROTOCOL_VERSIONS.len() - 1];
    let mut version = newest;
    if let Some(asked) = asked_version.as_str()
        && KNOWN_PROTOCOL_VERSIONS.contains(&asked)
    {
        version = asked;
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "naka", "version": env!("CARGO_PKG_VERSION") }
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two servers, `files` and `memory`, and rules that allow one tool on
    /// each and nothing else.
    fn gateway() -> Gateway {
        let mut tools = ToolTable::new();
        tools
            .add_server(
                "files",
                &[
                    json!({ "name": "read_text_file" }),
                    json!({ "name": "write_file" }),
                ],
            )
            .unwrap();
        tools
            .add_server("memory", &[json!({ "name": "read_graph" })])
            .unwrap();
        let rules = vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec![
                "files/read_text_file".to_string(),
                "memory/read_graph".to_string(),
            ],
            needs_approval: vec![],
            path_rules: vec![],
        }];
        Gateway::new(tools, rules, "claude")
    }

    fn call(id: u64, tool: &str) -> String {
        json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": tool, "arguments": {} }
        })
        .to_string()
    }

    /// The lines a list of steps sends to the agent.
    fn to_agent(steps: &[Step]) -> Vec<Value> {
        let mut lines = Vec::new();
        for step in steps {
            if let Step::ToAgent(line) = step {
                lines.push(serde_json::from_str(line).unwrap());
            }
        }
        lines
    }

    /// The (server, message) pairs a list of steps sends to servers.
    fn to_servers(steps: &[Step]) -> Vec<(String, Value)> {
        let mut sent = Vec::new();
        for step in steps {
            if let Step::ToServer { server, line } = step {
                sent.push((server.clone(), serde_json::from_str(line).unwrap()));
            }
        }
        sent
    }

    #[test]
    fn answers_the_handshake_itself() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;
        let replies = to_agent(&gateway.from_agent(line));
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "naka");
    }

    #[test]
    fn offers_its_newest_version_for_one_it_does_not_know() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#;
        let replies = to_agent(&gateway.from_agent(line));
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    }

    #[test]
    fn lists_tools_from_every_server() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let replies = to_agent(&gateway.from_agent(line));
        let tools = replies[0]["result"]["tools"].as_array().unwrap();
        let mut names = Vec::new();
        for tool in tools {
            names.push(tool["name"].as_str().unwrap());
        }
        assert_eq!(
            names,
            [
                "files__read_text_file",
                "files__write_file",
                "memory__read_graph"
            ]
        );
    }

    #[test]
    fn sends_a_call_to_its_server_and_the_answer_back() {
        let mut gateway = gateway();
        let steps = gateway.from_agent(&call(7, "memory__read_graph"));
        let sent = to_servers(&steps);
        assert_eq!(sent.len(), 1);
        let (server, message) = &sent[0];
        assert_eq!(server, "memory");
        // The server sees its own tool name and Naka's call number.
        assert_eq!(message["params"]["name"], "read_graph");
        assert_eq!(message["id"], 1);

        let answer = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#;
        let replies = to_agent(&gateway.from_server("memory", answer));
        // The agent gets its own id back.
        assert_eq!(replies[0]["id"], 7);
    }

    #[test]
    fn gives_each_call_its_own_number() {
        let mut gateway = gateway();
        // The agent reuses id 1 for two calls to different servers.
        let first = to_servers(&gateway.from_agent(&call(1, "files__read_text_file")));
        let second = to_servers(&gateway.from_agent(&call(1, "memory__read_graph")));
        assert_ne!(first[0].1["id"], second[0].1["id"]);
    }

    #[test]
    fn refuses_a_tool_the_rules_do_not_allow() {
        let mut gateway = gateway();
        let steps = gateway.from_agent(&call(3, "files__write_file"));
        assert!(to_servers(&steps).is_empty(), "nothing may reach a server");
        let replies = to_agent(&steps);
        assert_eq!(replies[0]["id"], 3);
        assert_eq!(replies[0]["result"]["isError"], true);
        // The log entry still names the server, for the replay card.
        let Step::Log(blocked) = &steps[0] else {
            panic!("first step should be the log entry");
        };
        assert_eq!(blocked.server.as_deref(), Some("files"));
    }

    #[test]
    fn drops_an_answer_from_the_wrong_server() {
        let mut gateway = gateway();
        gateway.from_agent(&call(7, "memory__read_graph"));
        let answer = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
        assert!(to_agent(&gateway.from_server("files", answer)).is_empty());
        // The right server can still answer it.
        assert_eq!(to_agent(&gateway.from_server("memory", answer)).len(), 1);
    }

    #[test]
    fn says_no_to_a_server_request() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","id":"r1","method":"roots/list"}"#;
        let steps = gateway.from_server("files", line);
        assert!(to_agent(&steps).is_empty());
        let sent = to_servers(&steps);
        assert_eq!(sent[0].0, "files");
        assert_eq!(sent[0].1["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn answers_waiting_calls_when_a_server_stops() {
        let mut gateway = gateway();
        gateway.from_agent(&call(7, "memory__read_graph"));
        assert!(gateway.has_waiting_calls());
        let replies = to_agent(&gateway.server_closed("memory"));
        assert!(!gateway.has_waiting_calls());
        assert_eq!(replies[0]["id"], 7);
        assert_eq!(replies[0]["result"]["isError"], true);

        // Later calls to that server are refused straight away.
        let steps = gateway.from_agent(&call(8, "memory__read_graph"));
        assert!(to_servers(&steps).is_empty());
        assert_eq!(to_agent(&steps)[0]["id"], 8);
    }

    #[test]
    fn says_no_to_requests_it_does_not_handle() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","id":4,"method":"resources/list"}"#;
        let replies = to_agent(&gateway.from_agent(line));
        assert_eq!(replies[0]["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn only_logs_notifications() {
        let mut gateway = gateway();
        let line = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let steps = gateway.from_agent(line);
        assert_eq!(steps.len(), 1);
        assert!(matches!(steps[0], Step::Log(_)));
    }
}
