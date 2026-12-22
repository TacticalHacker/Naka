//! Decides whether an agent may call a tool.

use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::paths::PathRule;

/// The answer for one tool call.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Allow,
    Deny { reason: String },
    NeedsApproval { reason: String },
}

/// Why a check could not run at all.
#[derive(Debug, PartialEq)]
pub enum PolicyError {
    UnknownAgent(String),
}

// `Display` is Rust's version of `toString()` in Java/TS: it decides what
// `format!("{e}")` prints. `Debug` (from the derive above) is the developer
// view, like a JSON dump; `Display` is the sentence a human reads. Rust never
// makes one up for you, so you write it once per type.
impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PolicyError::UnknownAgent(agent) => {
                write!(
                    f,
                    "no rules exist for agent `{agent}`, so every call is refused"
                )
            }
        }
    }
}

// An empty `impl` is enough: `std::error::Error` has default methods for
// everything. Implementing it marks PolicyError as "a real error type", so it
// can be returned anywhere Rust expects an error (more on that in config.rs).
impl std::error::Error for PolicyError {}

/// One agent and the tools it may call.
///
/// `Deserialize` lets serde build this struct straight from the config file.
/// In `naka.toml` each `[[agents]]` block becomes one `AgentRule`, and the
/// TOML keys must match the field names below.
#[derive(Debug, Deserialize)]
// Refuse keys we don't know. Without this, a typo like `alowed_tools` would be
// silently ignored and the agent would quietly lose its allow-list. Serde
// ignores unknown keys by default (like Jackson with FAIL_ON_UNKNOWN_PROPERTIES
// turned off), so we opt in to strict. ADR 0007: "unknown keys are an error".
#[serde(deny_unknown_fields)]
pub struct AgentRule {
    pub agent: String,
    pub allowed_tools: Vec<String>,
    // `default` means: if the key is missing, use `Vec::default()`, which is
    // an empty list. Most agents won't need approvals, so the key is optional.
    #[serde(default)]
    pub needs_approval: Vec<String>,
    /// Extra checks on the paths inside calls to allowed tools. In TOML,
    /// each one is an `[[agents.path_rules]]` block under its agent. Optional.
    #[serde(default)]
    pub path_rules: Vec<PathRule>,
}

/// Checks one call. A known agent always gets a Decision;
/// an agent with no rule at all is an error.
pub fn check(rules: &[AgentRule], agent: &str, tool: &str) -> Result<Decision, PolicyError> {
    for rule in rules {
        if rule.agent == agent {
            let tool = tool.to_string();
            if rule.allowed_tools.contains(&tool) {
                return Ok(Decision::Allow);
            }
            if rule.needs_approval.contains(&tool) {
                return Ok(Decision::NeedsApproval {
                    reason: format!("{tool} needs approval for {agent}"),
                });
            }
            return Ok(Decision::Deny {
                reason: format!("{tool} is not on {agent}'s allow-list"),
            });
        }
    }
    Err(PolicyError::UnknownAgent(agent.to_string()))
}

/// A decision plus *which part of naka.toml* made it, so the replay page
/// can show "allowed by agent "claude" › allowed_tools" instead of a bare
/// "allowed".
#[derive(Debug, PartialEq)]
pub struct Ruling {
    pub decision: Decision,
    /// Where the rule lives in the config, in words, such as
    /// `agent "claude" › path_rules #1`.
    pub rule: String,
}

/// Checks one call, its arguments included: first the tool name with
/// [`check`], then, for an allowed tool, every path rule that covers it.
/// One failing path rule turns Allow into Deny.
pub fn check_call(
    rules: &[AgentRule],
    agent: &str,
    tool: &str,
    arguments: &Value,
) -> Result<Ruling, PolicyError> {
    let decision = check(rules, agent, tool)?;
    let section = format!("agent \"{agent}\"");

    // Name checks first. `match` on a reference (`&decision`) looks inside
    // without moving the value out, so we can still return it below.
    match &decision {
        Decision::Allow => {}
        Decision::NeedsApproval { .. } => {
            return Ok(Ruling {
                decision,
                rule: format!("{section} › needs_approval"),
            });
        }
        Decision::Deny { .. } => {
            return Ok(Ruling {
                decision,
                rule: format!("{section} › allowed_tools (not listed there)"),
            });
        }
    }

    // `check` succeeded, so the agent has a rule. `find` hands back an
    // Option anyway, and `if let` handles it without an `unwrap` that could
    // crash.
    let mut checked = Vec::new();
    if let Some(rule) = rules.iter().find(|r| r.agent == agent) {
        // `enumerate` pairs each item with its position, like
        // `array.forEach((item, i) => ...)`. Positions start at 0, so we add
        // 1 to match how people count the blocks in the file.
        for (i, path_rule) in rule.path_rules.iter().enumerate() {
            if !path_rule.applies_to(tool) {
                continue;
            }
            let name = format!("path_rules #{}", i + 1);
            if let Err(reason) = path_rule.check(arguments) {
                return Ok(Ruling {
                    decision: Decision::Deny { reason },
                    rule: format!("{section} › {name}"),
                });
            }
            checked.push(name);
        }
    }

    // Allowed: say which lists let it through.
    let mut rule = format!("{section} › allowed_tools");
    if !checked.is_empty() {
        rule.push_str(&format!(", passed {}", checked.join(", ")));
    }
    Ok(Ruling {
        decision: Decision::Allow,
        rule,
    })
}

// ---------------------------------------------------------------------------
// Tests
//
// In Rust, unit tests usually live at the bottom of the file they test, not in
// a separate folder like Jest's `__tests__` or Maven's `src/test/java`.
//
// `#[cfg(test)]` means "only compile this module when running `cargo test`",
// so none of it ends up in the real `naka` program. Because `tests` is a child
// module of `policy`, it can also see private items (`use super::*`), so you
// never make something `pub` just to test it.
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that counts as a full path on this platform, and one outside
    /// it. `/work` has no drive letter, so on Windows it isn't a full path.
    /// `if cfg!(..)` works inside a `const`, because it is decided while
    /// compiling.
    const WORK: &str = if cfg!(windows) { r"C:\work" } else { "/work" };
    const OUTSIDE: &str = if cfg!(windows) { r"C:\etc" } else { "/etc" };

    /// `WORK` joined with `name`, as text, for a tool call's arguments.
    fn in_work(name: &str) -> String {
        std::path::Path::new(WORK).join(name).display().to_string()
    }

    /// A small rule set shared by the tests below.
    fn rules() -> Vec<AgentRule> {
        vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec!["list_directory".to_string()],
            needs_approval: vec!["write_file".to_string()],
            path_rules: vec![PathRule {
                tools: vec!["list_directory".to_string()],
                arguments: vec!["path".to_string()],
                allow_under: vec![WORK.to_string()],
                deny_names: vec![],
            }],
        }]
    }

    // `#[test]` is like `@Test` in JUnit or `it(...)` in Jest. A test passes
    // if it returns normally and fails if it panics. `assert_eq!` panics and
    // prints both sides when they differ. That's why Decision derives Debug
    // (to print it) and PartialEq (to compare it with `==`).
    #[test]
    fn allows_a_listed_tool() {
        assert_eq!(
            check(&rules(), "claude", "list_directory"),
            Ok(Decision::Allow)
        );
    }

    #[test]
    fn denies_a_tool_that_is_not_listed() {
        assert_eq!(
            check(&rules(), "claude", "read_text_file"),
            Ok(Decision::Deny {
                reason: "read_text_file is not on claude's allow-list".to_string()
            })
        );
    }

    #[test]
    fn holds_a_tool_that_needs_approval() {
        // `matches!` checks the shape only. `{ .. }` means "any reason text".
        let decision = check(&rules(), "claude", "write_file");
        assert!(matches!(decision, Ok(Decision::NeedsApproval { .. })));
    }

    #[test]
    fn refuses_an_agent_with_no_rules() {
        assert_eq!(
            check(&rules(), "cursor", "list_directory"),
            Err(PolicyError::UnknownAgent("cursor".to_string()))
        );
    }

    #[test]
    fn check_call_applies_path_rules_to_allowed_tools() {
        let inside = serde_json::json!({ "path": in_work("notes") });
        let outside = serde_json::json!({ "path": OUTSIDE });
        let allowed = check_call(&rules(), "claude", "list_directory", &inside).unwrap();
        assert_eq!(allowed.decision, Decision::Allow);
        assert_eq!(
            allowed.rule,
            r#"agent "claude" › allowed_tools, passed path_rules #1"#
        );

        let denied = check_call(&rules(), "claude", "list_directory", &outside).unwrap();
        assert!(matches!(denied.decision, Decision::Deny { .. }));
        assert_eq!(denied.rule, r#"agent "claude" › path_rules #1"#);
    }

    #[test]
    fn check_call_keeps_name_decisions() {
        // A tool that isn't allowed stays denied, whatever its arguments.
        let args = serde_json::json!({ "path": in_work("notes") });
        let ruling = check_call(&rules(), "claude", "read_text_file", &args).unwrap();
        assert!(matches!(ruling.decision, Decision::Deny { .. }));
        assert!(ruling.rule.contains("not listed"), "{}", ruling.rule);
        let held = check_call(&rules(), "claude", "write_file", &args).unwrap();
        assert_eq!(held.rule, r#"agent "claude" › needs_approval"#);
    }
}
