//! The checkpoint itself: reads one message from the agent, and for a tool
//! call decides whether it goes on to a server or gets answered by Naka.
//!
//! Nothing in this file reads or writes anything. Text and JSON go in, a
//! decision comes out, which makes it quick and easy to test. The rest of a
//! conversation (the handshake, tool lists) is handled in `gateway.rs`, and
//! all the reading, writing and process handling lives in `proxy.rs`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::policy::{AgentRule, Decision, Ruling, check_call};
use crate::router::{Route, ToolTable};

/// Naka's answer to a message it won't pass on.
///
/// `reply` goes back to the agent; the other fields go into the log so the
/// replay page can explain the card.
#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub reply: String,
    pub reason: String,
    pub outcome: Outcome,
    /// Which part of naka.toml made the call, if a rule ran at all.
    pub rule: Option<String>,
    /// Which server and tool the call was for, if Naka got that far.
    pub route: Option<Route>,
}

/// What the two functions below return when Naka says no.
///
/// `Box` puts the Refusal on the heap and keeps only a pointer here. A
/// `Result` is as big as its biggest side, and a Refusal holds five fields,
/// so without the box every `Ok` would carry that much empty space around
/// too (clippy points this out). In Java every object already lives on the
/// heap behind a reference; in Rust you choose, and `Box` is how.
pub type Refused = Box<Refusal>;

/// A tool call Naka will pass on: where it goes, and which rule let it.
#[derive(Debug, PartialEq)]
pub struct Pass {
    pub route: Route,
    pub rule: String,
}

/// Why Naka answered a message itself instead of forwarding it.
///
/// `Serialize` and `Deserialize` let this enum go into the JSON log and come
/// back out. `rename_all = "snake_case"` writes `Outcome::Held` as `"held"`,
/// which reads better in JSON than `"Held"`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The policy said no.
    Denied,
    /// The tool needs a person's OK, which doesn't exist yet.
    Held,
    /// The message wasn't a valid request, so Naka couldn't judge it.
    Invalid,
}

// JSON-RPC error codes from the JSON-RPC 2.0 spec, which MCP is built on.
// `i64` is a 64-bit whole number, like Java's `long`.
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;

/// Reads one line from the agent as a JSON-RPC message.
///
/// Naka **fails closed**: anything it can't read is refused, never passed
/// through. A gateway that forwards whatever it can't read can be tricked
/// by sending something it can't read.
pub fn read_message(line: &str) -> Result<Value, Refused> {
    // `match` on a Result is the everyday way to handle "this might fail"
    // in Rust. `Err(_)`: the `_` means we don't need the error's details.
    let msg: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => {
            return Err(invalid(
                &Value::Null,
                PARSE_ERROR,
                "Naka could not read this message as JSON, so it was not forwarded",
            ));
        }
    };
    // MCP messages are JSON objects. A bare number, string or array (an
    // old-style "batch") is refused rather than guessed at.
    if !msg.is_object() {
        return Err(invalid(
            &Value::Null,
            INVALID_REQUEST,
            "Naka only forwards single JSON-RPC messages (JSON objects)",
        ));
    }
    Ok(msg)
}

/// Decides one `tools/call` message: which server it goes to, and whether
/// the rules let it.
pub fn judge_call(
    msg: &Value,
    tools: &ToolTable,
    rules: &[AgentRule],
    agent: &str,
) -> Result<Pass, Refused> {
    let id = &msg["id"];

    // A tool call must name its tool. `let ... else` is "unwrap it, or run
    // this block and leave the function", like a guard clause in TS.
    let Some(name) = msg["params"]["name"].as_str() else {
        return Err(invalid(
            id,
            INVALID_PARAMS,
            "tools/call must have a string params.name",
        ));
    };

    // Which server owns this tool? A name Naka never listed is refused:
    // the agent may be guessing, or trying a tool from somewhere else.
    let Some(route) = tools.route(name) else {
        let reason = format!("Naka has no tool called {name}");
        return Err(Box::new(Refusal {
            reply: tool_error_reply(id, &format!("Naka refused this call: {reason}")),
            reason,
            outcome: Outcome::Invalid,
            rule: None,
            route: None,
        }));
    };

    // Ask the policy. Rules name tools as `<server>/<tool>`, so the rule
    // key for `files__read_text_file` is `files/read_text_file`.
    //
    // A `Ruling` is a struct, so the pattern below takes it apart in place:
    // `Ok(Ruling { decision, rule })` gives us both fields as variables,
    // like `const { decision, rule } = ruling` in JS.
    let arguments = &msg["params"]["arguments"];
    let (outcome, reason, rule) = match check_call(rules, agent, &route.rule_key(), arguments) {
        Ok(Ruling { decision, rule }) => match decision {
            Decision::Allow => {
                return Ok(Pass {
                    route: route.clone(),
                    rule,
                });
            }
            Decision::Deny { reason } => (Outcome::Denied, reason, rule),
            Decision::NeedsApproval { reason } => (Outcome::Held, reason, rule),
        },
        // Uses the Display we wrote for PolicyError in policy.rs. An agent
        // with no rules is a "no", so it counts as denied.
        Err(e) => (
            Outcome::Denied,
            e.to_string(),
            format!("no [[agents]] block for \"{agent}\""),
        ),
    };

    // What the agent (and the model behind it) reads. The log keeps the bare
    // `reason`; this adds who decided, so the model can't mistake it for
    // the server's own error.
    let text = match outcome {
        Outcome::Held => format!("Naka is holding this call: {reason}"),
        _ => format!("Naka denied this call: {reason}"),
    };
    Err(Box::new(Refusal {
        reply: tool_error_reply(id, &text),
        reason,
        outcome,
        rule: Some(rule),
        route: Some(route.clone()),
    }))
}

/// A normal MCP tool result marked as an error. The agent reads `text` like
/// any tool output, so the model sees why the call was refused.
pub fn tool_error_reply(id: &Value, text: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": text }],
            "isError": true
        }
    })
    .to_string()
}

/// A JSON-RPC protocol error, for messages that aren't valid requests.
pub fn rpc_error_reply(id: &Value, code: i64, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
    .to_string()
}

/// A refusal for a message that isn't a valid request. No rule ran.
fn invalid(id: &Value, code: i64, message: &str) -> Refused {
    Box::new(Refusal {
        reply: rpc_error_reply(id, code, message),
        reason: message.to_string(),
        outcome: Outcome::Invalid,
        rule: None,
        route: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<AgentRule> {
        vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec!["files/list_directory".to_string()],
            needs_approval: vec!["files/write_file".to_string()],
            path_rules: vec![],
            rate_limits: Vec::new(),
            key_env: None,
        }]
    }

    fn tools() -> ToolTable {
        let mut table = ToolTable::new();
        table
            .add_server(
                "files",
                &[
                    json!({ "name": "list_directory" }),
                    json!({ "name": "read_text_file" }),
                    json!({ "name": "write_file" }),
                ],
            )
            .unwrap();
        table
    }

    /// Reads and judges one tool call line, the way the gateway does.
    /// The `?` works here because both steps fail with the same `Refusal`.
    fn judge_line(line: &str, agent: &str) -> Result<Pass, Refused> {
        let msg = read_message(line)?;
        judge_call(&msg, &tools(), &rules(), agent)
    }

    /// The refusal's reply, parsed back into JSON so tests can look inside.
    fn reply_json(refusal: &Refusal) -> Value {
        serde_json::from_str(&refusal.reply).unwrap()
    }

    #[test]
    fn passes_an_allowed_call_to_its_server() {
        let line = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"files__list_directory","arguments":{"path":"/tmp"}}}"#;
        let pass = judge_line(line, "claude").unwrap();
        assert_eq!(pass.route.server, "files");
        assert_eq!(pass.route.tool, "list_directory");
        assert!(pass.rule.contains("allowed_tools"), "{}", pass.rule);
    }

    #[test]
    fn answers_a_denied_call_itself() {
        let line = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"files__read_text_file"}}"#;
        let refusal = judge_line(line, "claude").unwrap_err();
        assert_eq!(refusal.outcome, Outcome::Denied);
        assert_eq!(refusal.route.as_ref().unwrap().server, "files");
        let reply = reply_json(&refusal);
        // The reply must carry the same id, or the agent can't match it up.
        assert_eq!(reply["id"], 3);
        assert_eq!(reply["result"]["isError"], true);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("files/read_text_file"), "text was: {text}");
    }

    #[test]
    fn holds_a_call_that_needs_approval() {
        let line = r#"{"jsonrpc":"2.0","id":"abc","method":"tools/call","params":{"name":"files__write_file"}}"#;
        let refusal = judge_line(line, "claude").unwrap_err();
        assert_eq!(refusal.outcome, Outcome::Held);
        assert_eq!(reply_json(&refusal)["id"], "abc");
    }

    #[test]
    fn refuses_a_tool_no_server_has() {
        // The bare name, without the server in front, isn't in the table.
        let line =
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"list_directory"}}"#;
        let refusal = judge_line(line, "claude").unwrap_err();
        assert_eq!(refusal.outcome, Outcome::Invalid);
        assert!(
            refusal.reason.contains("no tool called"),
            "{}",
            refusal.reason
        );
    }

    #[test]
    fn refuses_calls_from_an_agent_with_no_rules() {
        let line = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"files__list_directory"}}"#;
        let refusal = judge_line(line, "cursor").unwrap_err();
        assert_eq!(refusal.outcome, Outcome::Denied);
    }

    #[test]
    fn fails_closed_on_a_line_that_is_not_json() {
        let reply = reply_json(&read_message("this is not json").unwrap_err());
        assert_eq!(reply["error"]["code"], PARSE_ERROR);
        assert_eq!(reply["id"], Value::Null);
    }

    #[test]
    fn fails_closed_on_a_batch() {
        let line = r#"[{"jsonrpc":"2.0","id":5,"method":"tools/call"}]"#;
        let reply = reply_json(&read_message(line).unwrap_err());
        assert_eq!(reply["error"]["code"], INVALID_REQUEST);
    }

    #[test]
    fn fails_closed_on_a_tool_call_with_no_name() {
        let line = r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{}}"#;
        let refusal = judge_line(line, "claude").unwrap_err();
        let reply = reply_json(&refusal);
        assert_eq!(reply["id"], 6);
        assert_eq!(reply["error"]["code"], INVALID_PARAMS);
    }
}
