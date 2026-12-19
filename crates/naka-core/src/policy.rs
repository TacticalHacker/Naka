//! Decides whether an agent may call a tool.

use std::fmt;

use serde::Deserialize;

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

    /// A small rule set shared by the tests below.
    fn rules() -> Vec<AgentRule> {
        vec![AgentRule {
            agent: "claude".to_string(),
            allowed_tools: vec!["list_directory".to_string()],
            needs_approval: vec!["write_file".to_string()],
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
}
