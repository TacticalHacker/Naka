//! Decides whether an agent may call a tool.

/// The answer for one tool call.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Allow,
    Deny { reason: String },
    NeedsApproval { reason: String },
}

/// Why a check could not run at all.
#[derive(Debug)]
pub enum PolicyError {
    UnknownAgent(String),
}

/// One agent and the tools it may call.
pub struct AgentRule {
    pub agent: String,
    pub allowed_tools: Vec<String>,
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
