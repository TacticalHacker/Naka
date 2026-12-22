//! Naka's status lines for people: which servers started, how many tools,
//! what went wrong. They go to stderr, never stdout, because stdout is the
//! MCP channel to the agent.
//!
//! Every line follows the Tactical Hacker log format (`th-logging` skill):
//!
//! ```text
//! proxy.server.ready run [1766145600123] server [files] ready: [secure-filesystem-server 1.0.0], [14] tools in [0.75]s
//! ```
//!
//! A fixed event id first, then `run [<id>]`, then a sentence with every
//! changing value in `[ ]`. The run id is the same number as the session on
//! the replay page, so a status line and a replay run are easy to match up.

/// Writes status lines to stderr for one run of Naka.
///
/// The entry point (`main.rs`) makes one and passes it in to whatever needs
/// it, rather than each part making its own (constructor injection). That
/// keeps the run id in one place.
#[derive(Debug, Clone)]
pub struct Logger {
    run_id: u64,
}

impl Logger {
    pub fn new(run_id: u64) -> Logger {
        Logger { run_id }
    }

    /// The id every line of this run carries.
    pub fn run_id(&self) -> u64 {
        self.run_id
    }

    /// `event` must be a fixed string such as `proxy.server.ready`, never
    /// built from variables, so a search for it finds every line of its kind.
    /// `&'static str` makes the compiler hold us to that: only text written
    /// in the code itself lives for the whole program (`'static`), so a
    /// `format!` result can't be passed here.
    pub fn info(&self, event: &'static str, message: &str) {
        eprintln!("{}", self.line(event, message));
    }

    /// The same as `info`. Failures use an event id ending in `.failed`.
    pub fn error(&self, event: &'static str, message: &str) {
        eprintln!("{}", self.line(event, message));
    }

    fn line(&self, event: &str, message: &str) -> String {
        format!("{event} run [{}] {message}", self.run_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_event_and_run_first() {
        let logger = Logger::new(42);
        assert_eq!(
            logger.line("proxy.ready", "[2] servers"),
            "proxy.ready run [42] [2] servers"
        );
    }
}
