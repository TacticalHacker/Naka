pub fn record(event: &str) {
    // Implementation for recording audit events
    println!("Audit event recorded: {}", event);
}

pub fn record_owned(event: String) {
    // Implementation for recording audit events with ownership
    println!("Audit event recorded: {}", event);
}

/// One thing that happened in Naka, kept for the audit log.
pub struct AuditEvent {
    pub agent: String,
    pub tool: String,
    pub allowed: bool,
}

impl AuditEvent {
    /// Builds a new event from borrowed text.
    pub fn new(agent: &str, tool: &str, allowed: bool) -> Self {
        Self {
            agent: agent.to_string(),
            tool: tool.to_string(),
            allowed,
        }
    }

    /// One readable line describing the event.
    pub fn summary(&self) -> String {
        let verdict = if self.allowed { "allowed" } else { "denied" };
        format!("{} called {}: {}", self.agent, self.tool, verdict)
    }
}
