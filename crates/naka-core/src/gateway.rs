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
//! ## Approvals
//!
//! A tool on an agent's `needs_approval` list doesn't run straight away.
//! If the agent's app can show questions to the person (MCP calls this
//! "elicitation"; Claude Code can), Naka holds the call and asks:
//!
//! ```text
//! agent ── tools/call ──> Naka                 (held)
//! agent <── elicitation/create ── Naka         "Allow this call?"
//! agent ── answer: accept, allow = true ──> Naka
//!                         Naka ── tools/call ──> server   (now it runs)
//! ```
//!
//! A "no", a closed question, or no answer in time (10 minutes unless
//! `[naka] approval_timeout_minutes` says otherwise) refuses the
//! call. An app that can't ask gets the refusal straight away, as before.
//!
//! Like `gate.rs`, this file does no reading or writing. Each method takes
//! one message and returns a list of [`Step`]s: "send this to the agent",
//! "send this to server X", "log this". `proxy.rs` carries the steps out.
//! That keeps every decision here testable with plain strings, no processes
//! or pipes needed.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use serde_json::{Value, json};

use crate::clock::Clock;
use crate::gate::{
    INVALID_REQUEST, METHOD_NOT_FOUND, Outcome, judge_call, read_message, rpc_error_reply,
    tool_error_reply,
};
use crate::limits::{Limited, RateLimiter};
use crate::message_log::{Approval, Direction, Record};
use crate::plugins::{CallCheck, CallInfo, Verdict};
use crate::policy::{AgentRule, Decision, check};
use crate::router::{Route, ToolTable};

/// MCP versions Naka knows. Naka only relies on parts that are the same in
/// all of them (the handshake, `tools/list`, `tools/call`).
const KNOWN_PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// Arguments longer than this are cut short in the approval question, so a
/// large file write doesn't flood the screen. The full call is in the log.
const MAX_SHOWN_ARGUMENTS: usize = 600;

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

/// A tool call waiting for the person's OK.
#[derive(Debug)]
struct Held {
    /// The agent's own line, logged again if the call goes ahead.
    line: String,
    /// The id the agent gave the call.
    agent_id: Value,
    route: Route,
    /// The number Naka gave the call. Every log line about it carries it.
    call_id: u64,
    /// The rule that held it, such as `agent "claude" › needs_approval`.
    rule: String,
    /// The message to send the server if the person allows it.
    forwarded: String,
    /// When Naka asked, from the injected clock.
    asked_at_ms: u64,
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
    /// Whether the agent's app said, at start-up, that it can show the
    /// person a question (the `elicitation` capability).
    can_ask: bool,
    /// Calls held for the person's OK, by the id of the question Naka sent.
    held: HashMap<String, Held>,
    /// Tells the time. `Box<dyn Clock>` means "some type that implements
    /// Clock, decided when the program runs": the real clock in Naka, a fake
    /// one in tests. Like a field typed with a Java interface.
    clock: Box<dyn Clock>,
    /// How long a held call waits for the person, from `[naka]
    /// approval_timeout_minutes`.
    approval_timeout_ms: u64,
    /// Counts recent calls, for `[[agents.rate_limits]]`.
    ///
    /// `Rc<RefCell<..>>` so several gateways (one per HTTP session) can
    /// share one limiter, and limits count per agent, not per connection.
    /// `Rc` shares ownership (like a reference in Java); `RefCell` lets the
    /// owners change it, with the borrow rules checked while running
    /// instead of while compiling. Fine here: everything runs on one thread.
    limiter: Rc<RefCell<RateLimiter>>,
    /// Rule plugins, if naka.toml has any. `dyn CallCheck` is "some type
    /// that checks calls": the real plugins, or a fake in tests.
    checks: Option<Rc<RefCell<dyn CallCheck>>>,
}

impl Gateway {
    pub fn new(
        tools: ToolTable,
        rules: Vec<AgentRule>,
        agent: &str,
        clock: Box<dyn Clock>,
        approval_timeout_ms: u64,
    ) -> Gateway {
        Gateway {
            tools,
            rules,
            agent: agent.to_string(),
            next_call_id: 1,
            pending: HashMap::new(),
            stopped: BTreeSet::new(),
            can_ask: false,
            held: HashMap::new(),
            clock,
            approval_timeout_ms,
            limiter: Rc::new(RefCell::new(RateLimiter::new())),
            checks: None,
        }
    }

    /// The agent this gateway checks calls for.
    pub fn agent(&self) -> &str {
        &self.agent
    }

    /// Uses `limiter` instead of this gateway's own, so several sessions of
    /// one agent share their limits.
    pub fn share_limiter(&mut self, limiter: Rc<RefCell<RateLimiter>>) {
        self.limiter = limiter;
    }

    /// Runs `checks` (the rule plugins) on every call the rules let through.
    pub fn use_checks(&mut self, checks: Rc<RefCell<dyn CallCheck>>) {
        self.checks = Some(checks);
    }

    /// Asks the plugins about a call. No plugins means allow.
    fn plugin_verdict(&self, route: &Route, msg: &Value) -> Verdict {
        let Some(checks) = &self.checks else {
            return Verdict::Allow;
        };
        let call = CallInfo {
            agent: &self.agent,
            server: &route.server,
            tool: &route.tool,
            arguments: &msg["params"]["arguments"],
            time_ms: self.clock.now_ms(),
        };
        checks.borrow_mut().check(&call)
    }

    /// Starts this gateway's call numbers at `first`. In `naka serve`, each
    /// session gets its own range, so the proxy can tell from a server's
    /// answer which session it belongs to.
    pub fn start_call_ids_at(&mut self, first: u64) {
        self.next_call_id = first;
    }

    /// Checks this agent's rate limits for `route`. With `count` true, a
    /// call that fits is also counted (it's about to run).
    fn rate_limit(&mut self, route: &Route, count: bool) -> Result<(), Limited> {
        let now = self.clock.now_ms();
        // Find this agent's limits. An agent with no block has none, but
        // its calls are refused before they get here anyway.
        let mut limits: &[crate::limits::RateLimit] = &[];
        for rule in &self.rules {
            if rule.agent == self.agent {
                limits = &rule.rate_limits;
            }
        }
        let key = route.rule_key();
        // `borrow_mut` opens the RefCell for changes until the end of this
        // statement.
        if count {
            self.limiter
                .borrow_mut()
                .take(&self.agent, limits, &key, now)
        } else {
            self.limiter
                .borrow_mut()
                .check(&self.agent, limits, &key, now)
        }
    }

    /// The tools this agent may use or ask for: the ones on its
    /// `allowed_tools` or `needs_approval` lists. Every other tool is left
    /// out of its tool list, so the model never sees (or tries) tools it
    /// can't use. A call to a hidden tool is still refused, as before.
    pub fn visible_tools(&self) -> Vec<Value> {
        let mut visible = Vec::new();
        for tool in self.tools.listing() {
            // Every listed tool has a name and a route: the table made both.
            // The `else { continue }` arms only guard against that changing.
            let Some(name) = tool["name"].as_str() else {
                continue;
            };
            let Some(route) = self.tools.route(name) else {
                continue;
            };
            // `matches!` is a `match` that answers true or false: "does this
            // value fit one of these patterns?" `|` lists two patterns, and
            // `{ .. }` ignores the reason inside NeedsApproval.
            let decision = check(&self.rules, &self.agent, &route.rule_key());
            if matches!(
                decision,
                Ok(Decision::Allow | Decision::NeedsApproval { .. })
            ) {
                visible.push(tool.clone());
            }
        }
        visible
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
                // An app that can show the person a question lists
                // `elicitation` among its capabilities.
                self.can_ask = msg["params"]["capabilities"]["elicitation"].is_object();
                let reply = initialize_reply(&id, &msg["params"]["protocolVersion"]);
                answer(Record::new(Direction::AgentToNaka, line), reply)
            }
            "tools/list" if is_request => {
                let reply = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "tools": self.visible_tools() }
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
            // The agent gave up on a call. If it was waiting for the
            // person, take the question back.
            "notifications/cancelled" if !is_request => {
                let mut steps = vec![Step::Log(Record::new(Direction::AgentToNaka, line))];
                let cancelled = &msg["params"]["requestId"];
                let mut question = None;
                for (id, held) in &self.held {
                    if held.agent_id == *cancelled {
                        question = Some(id.clone());
                    }
                }
                if let Some(question) = question {
                    steps.extend(self.withdraw(&question, "the agent cancelled the call"));
                }
                steps
            }
            // An answer from the agent's app. The only questions Naka asks
            // it are approvals.
            "" if is_request => self.approval_answered(line, &msg),
            // Notifications (no id): nothing to send back, only log it.
            _ => vec![Step::Log(Record::new(Direction::AgentToNaka, line))],
        }
    }

    /// Judges a tool call, then sends it to its server or refuses it.
    fn call_tool(&mut self, line: &str, msg: &Value) -> Vec<Step> {
        let pass = match judge_call(msg, &self.tools, &self.rules, &self.agent) {
            Ok(pass) => pass,
            Err(refusal) => {
                let refusal = *refusal;
                // A call that needs approval waits for the person, if the
                // agent's app can ask them. `if let ... &&` checks the
                // pattern and the conditions together (a "let chain").
                if refusal.outcome == Outcome::Held
                    && self.can_ask
                    && let Some(route) = &refusal.route
                    && !self.stopped.contains(&route.server)
                {
                    // No point asking the person about a call that's over
                    // its limit: refuse it now.
                    let route = route.clone();
                    if let Err(limited) = self.rate_limit(&route, false) {
                        return limited_reply(line, &msg["id"], route, limited);
                    }
                    // A plugin can still say no before anyone is asked.
                    if let Verdict::Deny { reason, rule } = self.plugin_verdict(&route, msg) {
                        return limited_reply(line, &msg["id"], route, Limited { reason, rule });
                    }
                    let rule = refusal.rule.clone().unwrap_or_default();
                    return self.hold(line, msg, route, rule);
                }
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

        let route = Route { server, tool };
        // The rule plugins, if any: they can deny the call, or ask for a
        // person's OK, but never allow what naka.toml didn't.
        match self.plugin_verdict(&route, msg) {
            Verdict::Allow => {}
            Verdict::Deny { reason, rule } => {
                return limited_reply(line, &msg["id"], route, Limited { reason, rule });
            }
            Verdict::Ask { reason, rule } => {
                if self.can_ask {
                    if let Err(limited) = self.rate_limit(&route, false) {
                        return limited_reply(line, &msg["id"], route, limited);
                    }
                    return self.hold(line, msg, route, rule);
                }
                let mut blocked = Record::new(Direction::Blocked, line);
                blocked.outcome = Some(Outcome::Held);
                blocked.reason = Some(reason.clone());
                blocked.rule = Some(rule);
                blocked.server = Some(route.server);
                blocked.tool = Some(route.tool);
                let reply =
                    tool_error_reply(&msg["id"], &format!("Naka is holding this call: {reason}"));
                return answer(blocked, reply);
            }
        }
        if let Err(limited) = self.rate_limit(&route, true) {
            return limited_reply(line, &msg["id"], route, limited);
        }
        let call_id = self.new_call_id();
        let forwarded = forwarded_line(msg, call_id, &route.tool);
        self.send_to_server(
            line,
            msg["id"].clone(),
            route,
            call_id,
            pass.rule,
            forwarded,
        )
    }

    /// The next of Naka's own call numbers.
    fn new_call_id(&mut self) -> u64 {
        let call_id = self.next_call_id;
        self.next_call_id += 1;
        call_id
    }

    /// Sends a judged call to its server and remembers it until the answer
    /// comes back.
    fn send_to_server(
        &mut self,
        line: &str,
        agent_id: Value,
        route: Route,
        call_id: u64,
        rule: String,
        forwarded: String,
    ) -> Vec<Step> {
        let mut record = Record::new(Direction::AgentToServer, line);
        record.rule = Some(rule);
        record.server = Some(route.server.clone());
        record.tool = Some(route.tool.clone());
        record.call_id = Some(call_id);

        self.pending.insert(
            call_id,
            Pending {
                agent_id,
                server: route.server.clone(),
                tool: route.tool,
            },
        );
        vec![
            Step::Log(record),
            Step::ToServer {
                server: route.server,
                line: forwarded,
            },
        ]
    }

    /// Holds a call that needs approval, and asks the person about it.
    fn hold(&mut self, line: &str, msg: &Value, route: Route, rule: String) -> Vec<Step> {
        let call_id = self.new_call_id();
        // Naka's own questions use text ids, so they can never be mistaken
        // for the numbers the agent uses for its requests.
        let question_id = format!("naka-approval-{call_id}");

        let mut record = Record::new(Direction::Blocked, line);
        record.outcome = Some(Outcome::Held);
        record.reason = Some("waiting for your OK".to_string());
        record.rule = Some(rule.clone());
        record.server = Some(route.server.clone());
        record.tool = Some(route.tool.clone());
        record.call_id = Some(call_id);

        let question = json!({
            "jsonrpc": "2.0",
            "id": question_id,
            "method": "elicitation/create",
            "params": {
                "message": question_text(&self.agent, &route, &msg["params"]["arguments"], &rule, &self.wait_text()),
                // The form: one tick box. The person has to tick it *and*
                // accept, so a stray Enter on the form doesn't allow the call.
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "allow": {
                            "type": "boolean",
                            "title": "Allow this call",
                            "description": "Tick to let Naka run it",
                            "default": false
                        }
                    },
                    "required": ["allow"]
                }
            }
        })
        .to_string();
        let mut asked = Record::new(Direction::ApprovalAsked, question.clone());
        asked.server = Some(route.server.clone());
        asked.tool = Some(route.tool.clone());
        asked.call_id = Some(call_id);

        let forwarded = forwarded_line(msg, call_id, &route.tool);
        self.held.insert(
            question_id,
            Held {
                line: line.to_string(),
                agent_id: msg["id"].clone(),
                route,
                call_id,
                rule,
                forwarded,
                asked_at_ms: self.clock.now_ms(),
            },
        );
        vec![Step::Log(record), Step::Log(asked), Step::ToAgent(question)]
    }

    /// Handles the person's answer to an approval question.
    fn approval_answered(&mut self, line: &str, msg: &Value) -> Vec<Step> {
        let mut answered = Record::new(Direction::ApprovalAnswered, line);
        // Naka's question ids are text; a number id can't be one of them.
        // `remove` takes the held call out, so it's decided only once.
        let question = msg["id"].as_str().unwrap_or("");
        let Some(held) = self.held.remove(question) else {
            answered.direction = Direction::AgentToNaka;
            answered.reason = Some("an answer to a question Naka isn't waiting for".to_string());
            return vec![Step::Log(answered)];
        };
        answered.server = Some(held.route.server.clone());
        answered.tool = Some(held.route.tool.clone());
        answered.call_id = Some(held.call_id);

        // Allowed only when the person accepted the form *and* ticked the
        // box. Anything else (decline, closing the form, an error from the
        // app, a form with the box unticked) is a no.
        let result = &msg["result"];
        let allowed = result["action"] == "accept" && result["content"]["allow"] == true;
        if !allowed {
            let why = match result["action"].as_str() {
                Some("decline") => "you declined it",
                Some("cancel") => "you closed the question without answering",
                Some("accept") => "you accepted without ticking Allow",
                _ => "your app could not show the question",
            };
            answered.approval = Some(Approval::Declined);
            answered.reason = Some(why.to_string());
            let mut steps = vec![Step::Log(answered)];
            steps.extend(refuse_held(
                &held,
                &format!("Naka did not run this call: {why}"),
            ));
            return steps;
        }

        answered.approval = Some(Approval::Allowed);
        let mut steps = vec![Step::Log(answered)];
        // The server may have stopped while the person was deciding.
        if self.stopped.contains(&held.route.server) {
            let text = format!(
                "Naka could not run this call: server {} has stopped",
                held.route.server
            );
            steps.extend(refuse_held(&held, &text));
            return steps;
        }
        // The limit may have filled up while the person was deciding.
        if let Err(limited) = self.rate_limit(&held.route, true) {
            steps.extend(refuse_held(
                &held,
                &format!("Naka did not run this call: {}", limited.reason),
            ));
            return steps;
        }
        let rule = format!("{}, allowed by you", held.rule);
        steps.extend(self.send_to_server(
            &held.line,
            held.agent_id,
            held.route,
            held.call_id,
            rule,
            held.forwarded,
        ));
        steps
    }

    /// Refuses every held call that has waited longer than the time limit.
    /// The proxy calls this about once a second.
    pub fn expire_held(&mut self) -> Vec<Step> {
        let now = self.clock.now_ms();
        let mut expired = Vec::new();
        for (question, held) in &self.held {
            if now.saturating_sub(held.asked_at_ms) >= self.approval_timeout_ms {
                expired.push(question.clone());
            }
        }
        // Oldest first, so the log reads in order.
        expired.sort();
        let why = format!("nobody answered within {}", self.wait_text());
        let mut steps = Vec::new();
        for question in expired {
            steps.extend(self.answer_held(&question, Approval::NoAnswer, &why));
        }
        steps
    }

    /// The time limit in words, such as "10 minutes".
    fn wait_text(&self) -> String {
        let minutes = self.approval_timeout_ms / 60_000;
        if minutes == 1 {
            "1 minute".to_string()
        } else {
            format!("{minutes} minutes")
        }
    }

    /// Takes back a question nobody needs answered any more, and refuses its
    /// call.
    fn withdraw(&mut self, question: &str, why: &str) -> Vec<Step> {
        self.answer_held(question, Approval::Withdrawn, why)
    }

    /// Ends a held call without the person's answer: refuses it, and tells
    /// the app to take its question off the screen.
    fn answer_held(&mut self, question: &str, approval: Approval, why: &str) -> Vec<Step> {
        let Some(held) = self.held.remove(question) else {
            return Vec::new();
        };
        let cancel = json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": question, "reason": why }
        })
        .to_string();
        let mut record = Record::new(Direction::ApprovalAnswered, cancel.clone());
        record.server = Some(held.route.server.clone());
        record.tool = Some(held.route.tool.clone());
        record.call_id = Some(held.call_id);
        record.approval = Some(approval);
        record.reason = Some(why.to_string());

        let mut steps = vec![Step::Log(record), Step::ToAgent(cancel)];
        steps.extend(refuse_held(
            &held,
            &format!("Naka did not run this call: {why}"),
        ));
        steps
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

        // Held calls for this server can't run now, whatever the answer.
        let mut questions = Vec::new();
        for (question, held) in &self.held {
            if held.route.server == server {
                questions.push(question.clone());
            }
        }
        questions.sort();
        let mut withdrawn = Vec::new();
        for question in questions {
            withdrawn.extend(self.withdraw(&question, &format!("server {server} stopped")));
        }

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

        let mut steps = withdrawn;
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

/// The message to send a server: the agent's call, with Naka's call number
/// in place of the agent's id, and the tool's own name in place of
/// `files__read_text_file`. `clone` copies the JSON so we can change it.
fn forwarded_line(msg: &Value, call_id: u64, tool: &str) -> String {
    let mut forwarded = msg.clone();
    forwarded["id"] = json!(call_id);
    forwarded["params"]["name"] = json!(tool);
    forwarded.to_string()
}

/// Steps that refuse a call that went over a rate limit.
fn limited_reply(line: &str, id: &Value, route: Route, limited: Limited) -> Vec<Step> {
    let mut blocked = Record::new(Direction::Blocked, line);
    blocked.outcome = Some(Outcome::Denied);
    blocked.reason = Some(limited.reason.clone());
    blocked.rule = Some(limited.rule);
    blocked.server = Some(route.server);
    blocked.tool = Some(route.tool);
    let reply = tool_error_reply(id, &format!("Naka denied this call: {}", limited.reason));
    answer(blocked, reply)
}

/// Steps that refuse a held call: log Naka's answer and send it.
fn refuse_held(held: &Held, text: &str) -> Vec<Step> {
    let reply = tool_error_reply(&held.agent_id, text);
    let mut record = Record::new(Direction::NakaToAgent, reply.clone());
    record.server = Some(held.route.server.clone());
    record.tool = Some(held.route.tool.clone());
    record.call_id = Some(held.call_id);
    vec![Step::Log(record), Step::ToAgent(reply)]
}

/// The question the person reads in their app.
fn question_text(agent: &str, route: &Route, arguments: &Value, rule: &str, wait: &str) -> String {
    let mut shown = if arguments.is_null() {
        "(none)".to_string()
    } else {
        arguments.to_string()
    };
    // Cut by characters, not bytes: cutting a string in the middle of a
    // multi-byte character (an emoji, say) would panic.
    if shown.chars().count() > MAX_SHOWN_ARGUMENTS {
        let cut: String = shown.chars().take(MAX_SHOWN_ARGUMENTS).collect();
        shown = format!("{cut}… (cut short; the full call is in the Naka log)");
    }
    format!(
        "Agent \"{agent}\" wants to run {} on server \"{}\".\n\n\
         Arguments: {shown}\n\n\
         Your naka.toml says this needs your OK ({rule}). \
         Tick Allow and accept to run it, or decline to refuse it. \
         Naka refuses it if nobody answers within {wait}.",
        route.tool, route.server
    )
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
    use std::cell::Cell;
    use std::rc::Rc;

    /// The approval time limit the tests use.
    const TEN_MINUTES: u64 = 10 * 60 * 1000;

    /// A clock a test can move by hand.
    ///
    /// The gateway owns its clock, but the test still needs to change the
    /// time afterwards. `Rc<Cell<u64>>` is a number two owners can share
    /// (`Rc`, "reference counted") and change through a shared reference
    /// (`Cell`). Cloning the `Rc` copies the pointer, not the number, so the
    /// test and the gateway see the same time.
    #[derive(Clone)]
    struct FakeClock(Rc<Cell<u64>>);

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.0.get()
        }
    }

    /// Two servers, `files` and `memory`, and rules that allow one tool on
    /// each, hold `memory/create_entities` for approval, and refuse the rest.
    fn gateway() -> Gateway {
        gateway_with_clock(FakeClock(Rc::new(Cell::new(0))))
    }

    fn gateway_with_clock(clock: FakeClock) -> Gateway {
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
            .add_server(
                "memory",
                &[
                    json!({ "name": "read_graph" }),
                    json!({ "name": "create_entities" }),
                ],
            )
            .unwrap();
        let rules = vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec![
                "files/read_text_file".to_string(),
                "memory/read_graph".to_string(),
            ],
            needs_approval: vec!["memory/create_entities".to_string()],
            path_rules: vec![],
            rate_limits: Vec::new(),
            key_env: None,
        }];
        Gateway::new(tools, rules, "claude", Box::new(clock), TEN_MINUTES)
    }

    #[test]
    fn a_rate_limit_refuses_calls_over_it_until_the_window_passes() {
        let clock = FakeClock(Rc::new(Cell::new(0)));
        let mut gateway = gateway_with_clock(clock.clone());
        // One call to read_text_file per minute.
        gateway.rules[0].rate_limits.push(crate::limits::RateLimit {
            tools: vec!["files/read_text_file".to_string()],
            calls: 1,
            per_minutes: 1,
        });
        assert_eq!(
            to_servers(&gateway.from_agent(&call(1, "files__read_text_file"))).len(),
            1
        );

        let refused = gateway.from_agent(&call(2, "files__read_text_file"));
        assert!(to_servers(&refused).is_empty(), "the server never sees it");
        let text = to_agent(&refused)[0]["result"]["content"][0]["text"].clone();
        assert!(
            text.as_str().unwrap().contains("rate limit reached"),
            "{text}"
        );

        // Other tools aren't limited.
        assert_eq!(
            to_servers(&gateway.from_agent(&call(3, "memory__read_graph"))).len(),
            1
        );

        // A minute later, the limit has room again.
        clock.0.set(60_000);
        assert_eq!(
            to_servers(&gateway.from_agent(&call(4, "files__read_text_file"))).len(),
            1
        );
    }

    /// A plugin stand-in that denies any call whose arguments mention "evil",
    /// and asks about any that mention "big".
    struct FakeCheck;

    impl CallCheck for FakeCheck {
        fn check(&mut self, call: &CallInfo) -> Verdict {
            let text = call.arguments.to_string();
            if text.contains("evil") {
                return Verdict::Deny {
                    reason: "evil is not allowed".to_string(),
                    rule: "plugin \"fake\"".to_string(),
                };
            }
            if text.contains("big") {
                return Verdict::Ask {
                    reason: "big change".to_string(),
                    rule: "plugin \"fake\"".to_string(),
                };
            }
            Verdict::Allow
        }
    }

    #[test]
    fn plugins_can_deny_or_hold_an_allowed_call() {
        let mut gateway = gateway();
        gateway.use_checks(Rc::new(RefCell::new(FakeCheck)));
        start_with_questions(&mut gateway);
        let with = |id: u64, text: &str| {
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": { "name": "files__read_text_file", "arguments": { "path": text } } })
            .to_string()
        };
        assert_eq!(to_servers(&gateway.from_agent(&with(1, "fine"))).len(), 1);

        let denied = gateway.from_agent(&with(2, "evil"));
        assert!(to_servers(&denied).is_empty());
        assert!(
            to_agent(&denied)[0]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("evil is not allowed")
        );

        let held = gateway.from_agent(&with(3, "big"));
        assert!(to_servers(&held).is_empty());
        assert_eq!(to_agent(&held)[0]["method"], "elicitation/create");
    }

    /// The handshake from an app that can show questions to the person.
    fn start_with_questions(gateway: &mut Gateway) {
        let line = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{"elicitation":{}}}}"#;
        gateway.from_agent(line);
    }

    /// The person's answer to Naka's question `question`.
    fn answer_with(question: &str, result: Value) -> String {
        json!({ "jsonrpc": "2.0", "id": question, "result": result }).to_string()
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
        // `files__write_file` is on no list for "claude", so it's hidden.
        // `memory__create_entities` needs approval, so it stays.
        assert_eq!(
            names,
            [
                "files__read_text_file",
                "memory__read_graph",
                "memory__create_entities"
            ]
        );
    }

    #[test]
    fn an_agent_with_no_rules_sees_no_tools() {
        let mut tools = ToolTable::new();
        tools
            .add_server("files", &[json!({ "name": "read_text_file" })])
            .unwrap();
        let clock = FakeClock(Rc::new(Cell::new(0)));
        let gateway = Gateway::new(tools, vec![], "claude", Box::new(clock), TEN_MINUTES);
        assert!(gateway.visible_tools().is_empty());
    }

    #[test]
    fn a_hidden_tool_is_still_refused() {
        let mut gateway = gateway();
        let steps = gateway.from_agent(&call(9, "files__write_file"));
        assert!(to_servers(&steps).is_empty());
        assert_eq!(to_agent(&steps)[0]["result"]["isError"], true);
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

    #[test]
    fn refuses_a_held_call_when_the_app_cannot_ask() {
        let mut gateway = gateway();
        // No `elicitation` in this handshake.
        let steps = gateway.from_agent(&call(5, "memory__create_entities"));
        assert!(to_servers(&steps).is_empty());
        let text = to_agent(&steps)[0]["result"]["content"][0]["text"].clone();
        assert!(text.as_str().unwrap().contains("holding"), "{text}");
    }

    #[test]
    fn asks_and_runs_a_held_call_once_allowed() {
        let mut gateway = gateway();
        start_with_questions(&mut gateway);

        let steps = gateway.from_agent(&call(5, "memory__create_entities"));
        assert!(to_servers(&steps).is_empty(), "nothing runs before the OK");
        let question = &to_agent(&steps)[0];
        assert_eq!(question["method"], "elicitation/create");
        let message = question["params"]["message"].as_str().unwrap();
        assert!(message.contains("create_entities"), "{message}");

        let id = question["id"].as_str().unwrap();
        let yes = answer_with(
            id,
            json!({ "action": "accept", "content": { "allow": true } }),
        );
        let steps = gateway.from_agent(&yes);
        let sent = to_servers(&steps);
        assert_eq!(sent[0].0, "memory");
        assert_eq!(sent[0].1["params"]["name"], "create_entities");

        // The server's answer goes back to the agent under its own id.
        let call_id = sent[0].1["id"].as_u64().unwrap();
        let done = json!({ "jsonrpc": "2.0", "id": call_id, "result": {} }).to_string();
        assert_eq!(to_agent(&gateway.from_server("memory", &done))[0]["id"], 5);
    }

    #[test]
    fn a_no_or_an_unticked_box_refuses_the_call() {
        let answers = [
            json!({ "action": "decline" }),
            json!({ "action": "cancel" }),
            json!({ "action": "accept", "content": { "allow": false } }),
        ];
        for result in answers {
            let mut gateway = gateway();
            start_with_questions(&mut gateway);
            let steps = gateway.from_agent(&call(5, "memory__create_entities"));
            let id = to_agent(&steps)[0]["id"].as_str().unwrap().to_string();

            let steps = gateway.from_agent(&answer_with(&id, result));
            assert!(to_servers(&steps).is_empty());
            let reply = &to_agent(&steps)[0];
            assert_eq!(reply["id"], 5);
            assert_eq!(reply["result"]["isError"], true);
        }
    }

    #[test]
    fn refuses_a_held_call_after_ten_minutes() {
        let clock = FakeClock(Rc::new(Cell::new(1_000)));
        let mut gateway = gateway_with_clock(clock.clone());
        start_with_questions(&mut gateway);
        gateway.from_agent(&call(5, "memory__create_entities"));

        clock.0.set(1_000 + TEN_MINUTES - 1);
        assert!(gateway.expire_held().is_empty(), "not yet");

        clock.0.set(1_000 + TEN_MINUTES);
        let replies = to_agent(&gateway.expire_held());
        // First the question is taken back, then the call is refused.
        assert_eq!(replies[0]["method"], "notifications/cancelled");
        assert_eq!(replies[1]["id"], 5);
        assert_eq!(replies[1]["result"]["isError"], true);
    }

    #[test]
    fn an_answer_counts_only_once() {
        let mut gateway = gateway();
        start_with_questions(&mut gateway);
        let steps = gateway.from_agent(&call(5, "memory__create_entities"));
        let id = to_agent(&steps)[0]["id"].as_str().unwrap().to_string();
        let yes = answer_with(
            &id,
            json!({ "action": "accept", "content": { "allow": true } }),
        );
        assert_eq!(to_servers(&gateway.from_agent(&yes)).len(), 1);
        assert!(to_servers(&gateway.from_agent(&yes)).is_empty());
    }

    #[test]
    fn takes_the_question_back_when_the_agent_cancels() {
        let mut gateway = gateway();
        start_with_questions(&mut gateway);
        gateway.from_agent(&call(5, "memory__create_entities"));
        let cancel =
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#;
        let replies = to_agent(&gateway.from_agent(cancel));
        assert_eq!(replies[0]["method"], "notifications/cancelled");
        assert_eq!(replies[0]["params"]["requestId"], "naka-approval-1");
    }
}
