//! The checkpoint itself: looks at one message from the agent and decides
//! whether it goes on to the server or gets answered by Naka.
//!
//! Nothing in this file reads or writes anything. It takes a line of text in
//! and hands a verdict back, which makes it quick and easy to test. All the
//! reading, writing and process handling lives in `proxy.rs`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::policy::{AgentRule, Decision, Ruling, check_call};

/// What to do with one message from the agent.
///
/// This is an enum where each case can carry its own data. TypeScript would
/// write it as a union: `{ kind: "forward" } | { kind: "reply", reply: string,
/// reason: string }`. Java would need a sealed interface and two records.
/// Rust's `match` then forces whoever uses a Verdict to handle both cases.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Send the line on to the upstream server, unchanged. For a tool call,
    /// `rule` says which part of naka.toml allowed it; for anything else
    /// (the handshake, tool lists) it's None, because no rule was checked.
    Forward { rule: Option<String> },
    /// Don't send it. Write `reply` back to the agent instead.
    /// `reason` says why in plain words, `outcome` says what kind of refusal
    /// it was, and `rule` which part of naka.toml made the call, if any.
    /// All three go in the log so the replay page can explain the card.
    Reply {
        reply: String,
        reason: String,
        outcome: Outcome,
        rule: Option<String>,
    },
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
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const INVALID_PARAMS: i64 = -32602;

/// Decides what happens to one line the agent sent.
///
/// Naka **fails closed**: anything it can't understand is refused, never
/// passed through. A gateway that forwards whatever it can't read can be
/// tricked by sending something it can't read.
pub fn judge(line: &str, rules: &[AgentRule], agent: &str) -> Verdict {
    // 1. Is it JSON at all? The spike used `.ok()?` here, which let unreadable
    //    lines through to the server. Now an unreadable line gets an error.
    //
    //    `match` on a Result is the everyday way to handle "this might fail"
    //    in Rust. `Err(_)`: the `_` means we don't need the error's details.
    let msg: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => {
            return rpc_error(
                &Value::Null,
                PARSE_ERROR,
                "Naka could not read this message as JSON, so it was not forwarded",
            );
        }
    };

    // 2. MCP messages are JSON objects. A bare number, string or array
    //    (an old-style "batch") is refused rather than guessed at.
    if !msg.is_object() {
        return rpc_error(
            &Value::Null,
            INVALID_REQUEST,
            "Naka only forwards single JSON-RPC messages (JSON objects)",
        );
    }

    // 3. Only tool calls are checked for now. Everything else (the start-up
    //    handshake, `tools/list`, replies to the server's own requests) goes
    //    through. `msg["method"]` gives `Value::Null` when the key is missing,
    //    instead of crashing, so this comparison is safe either way.
    if msg["method"] != "tools/call" {
        return Verdict::Forward { rule: None };
    }

    // 4. A tool call must name its tool. `as_str()` returns an Option: Some
    //    if the value is a string, None if it's missing or another type.
    //    `let ... else` is "unwrap it, or run this block and leave the
    //    function". It reads like a guard clause in TS.
    let id = &msg["id"];
    let Some(tool) = msg["params"]["name"].as_str() else {
        return rpc_error(
            id,
            INVALID_PARAMS,
            "tools/call must have a string params.name",
        );
    };

    // 5. Ask the policy, passing the arguments so path rules can look at
    //    them. Allowed calls go through; everything else gets an answer from
    //    Naka, so the server never sees the call.
    let arguments = &msg["params"]["arguments"];
    //    A `Ruling` is a struct, so the pattern below takes it apart in
    //    place: `Ok(Ruling { decision, rule })` gives us both fields as
    //    variables, like `const { decision, rule } = ruling` in JS.
    let (outcome, reason, rule) = match check_call(rules, agent, tool, arguments) {
        Ok(Ruling { decision, rule }) => match decision {
            Decision::Allow => return Verdict::Forward { rule: Some(rule) },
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
    tool_error(id, reason, outcome, rule)
}

/// A normal MCP tool result marked as an error. The agent reads `text` like
/// any tool output, so the model sees why the call was refused.
fn tool_error(id: &Value, reason: String, outcome: Outcome, rule: String) -> Verdict {
    // What the agent (and the model behind it) reads. The log keeps the bare
    // `reason`; this adds who decided, so the model can't mistake it for
    // the server's own error.
    let text = match outcome {
        Outcome::Held => format!("Naka is holding this call: {reason}"),
        _ => format!("Naka denied this call: {reason}"),
    };
    let reply = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": text }],
            "isError": true
        }
    });
    Verdict::Reply {
        reply: reply.to_string(),
        reason,
        outcome,
        rule: Some(rule),
    }
}

/// A JSON-RPC protocol error, for messages that aren't valid tool calls at all.
fn rpc_error(id: &Value, code: i64, message: &str) -> Verdict {
    let reply = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    });
    Verdict::Reply {
        reply: reply.to_string(),
        reason: message.to_string(),
        outcome: Outcome::Invalid,
        // No rule ran: the message was refused before any rule could look.
        rule: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<AgentRule> {
        vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec!["list_directory".to_string()],
            needs_approval: vec!["write_file".to_string()],
            path_rules: vec![],
        }]
    }

    /// Runs `judge` and, for a Reply, parses the reply back into JSON so the
    /// tests can look inside it. Panics if the verdict was Forward.
    fn reply_json(line: &str) -> Value {
        match judge(line, &rules(), "claude") {
            Verdict::Reply { reply, .. } => serde_json::from_str(&reply).unwrap(),
            Verdict::Forward { .. } => panic!("expected a reply, got Forward for {line}"),
        }
    }

    #[test]
    fn forwards_messages_that_are_not_tool_calls() {
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        assert_eq!(
            judge(line, &rules(), "claude"),
            Verdict::Forward { rule: None }
        );
    }

    #[test]
    fn forwards_an_allowed_tool_call() {
        let line = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_directory","arguments":{"path":"/tmp"}}}"#;
        let Verdict::Forward { rule: Some(rule) } = judge(line, &rules(), "claude") else {
            panic!("an allowed call should be forwarded with its rule");
        };
        assert!(rule.contains("allowed_tools"), "{rule}");
    }

    #[test]
    fn answers_a_denied_call_itself() {
        let line =
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read_text_file"}}"#;
        let reply = reply_json(line);
        // The reply must carry the same id, or the agent can't match it up.
        assert_eq!(reply["id"], 3);
        assert_eq!(reply["result"]["isError"], true);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("denied"), "text was: {text}");
    }

    #[test]
    fn holds_a_call_that_needs_approval() {
        let line =
            r#"{"jsonrpc":"2.0","id":"abc","method":"tools/call","params":{"name":"write_file"}}"#;
        let reply = reply_json(line);
        assert_eq!(reply["id"], "abc");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("holding"), "text was: {text}");
    }

    #[test]
    fn says_what_kind_of_refusal_it_was() {
        let held =
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"write_file"}}"#;
        assert!(matches!(
            judge(held, &rules(), "claude"),
            Verdict::Reply {
                outcome: Outcome::Held,
                ..
            }
        ));
        assert!(matches!(
            judge("not json", &rules(), "claude"),
            Verdict::Reply {
                outcome: Outcome::Invalid,
                ..
            }
        ));
    }

    #[test]
    fn refuses_calls_from_an_agent_with_no_rules() {
        let line =
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_directory"}}"#;
        let verdict = judge(line, &rules(), "cursor");
        assert!(matches!(verdict, Verdict::Reply { .. }));
    }

    #[test]
    fn fails_closed_on_a_line_that_is_not_json() {
        let reply = reply_json("this is not json");
        assert_eq!(reply["error"]["code"], PARSE_ERROR);
        assert_eq!(reply["id"], Value::Null);
    }

    #[test]
    fn fails_closed_on_a_batch() {
        let line = r#"[{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"read_text_file"}}]"#;
        let reply = reply_json(line);
        assert_eq!(reply["error"]["code"], INVALID_REQUEST);
    }

    #[test]
    fn fails_closed_on_a_tool_call_with_no_name() {
        let line = r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{}}"#;
        let reply = reply_json(line);
        assert_eq!(reply["id"], 6);
        assert_eq!(reply["error"]["code"], INVALID_PARAMS);
    }
}
