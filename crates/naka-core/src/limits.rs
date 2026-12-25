//! Rate limits: "at most 20 calls to these tools every 60 minutes".
//!
//! Each `[[agents.rate_limits]]` block in naka.toml becomes a [`RateLimit`].
//! The [`RateLimiter`] remembers when each recent call happened, and says no
//! once a limit is used up. It forgets calls older than the window, so the
//! limit frees up again on its own (a "sliding window").

use std::collections::{HashMap, VecDeque};

use serde::Deserialize;

/// One rate limit, as written in naka.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimit {
    /// Tools it covers, as `server/tool`. `"*"` covers every tool.
    pub tools: Vec<String>,
    /// How many calls the window allows.
    pub calls: u32,
    /// How long the window is, in minutes.
    pub per_minutes: u64,
}

impl RateLimit {
    pub fn applies_to(&self, tool: &str) -> bool {
        for covered in &self.tools {
            if covered == "*" || covered == tool {
                return true;
            }
        }
        false
    }

    fn window_ms(&self) -> u64 {
        self.per_minutes * 60_000
    }
}

/// Why a call went over a limit, for the log and the agent.
#[derive(Debug, PartialEq)]
pub struct Limited {
    pub reason: String,
    /// Such as `agent "claude" › rate_limits #1`.
    pub rule: String,
}

/// Remembers recent calls, per agent and per limit.
///
/// The key is a tuple, `(agent, limit number)`. Tuples work as map keys the
/// way you'd hope, because Rust derives equality and hashing for them; in
/// Java you'd have to write a key class with `equals` and `hashCode`.
#[derive(Default)]
pub struct RateLimiter {
    /// When each recent call happened, oldest first. `VecDeque` is a queue
    /// you can push at the back and pop at the front cheaply, like an
    /// `ArrayDeque` in Java.
    used: HashMap<(String, usize), VecDeque<u64>>,
}

impl RateLimiter {
    pub fn new() -> RateLimiter {
        RateLimiter::default()
    }

    /// Checks every limit that covers `tool`, without counting the call.
    pub fn check(
        &mut self,
        agent: &str,
        limits: &[RateLimit],
        tool: &str,
        now_ms: u64,
    ) -> Result<(), Limited> {
        for (i, limit) in limits.iter().enumerate() {
            if !limit.applies_to(tool) {
                continue;
            }
            let times = self.recent(agent, i, limit, now_ms);
            if times.len() >= limit.calls as usize {
                let minutes = if limit.per_minutes == 1 {
                    "minute".to_string()
                } else {
                    format!("{} minutes", limit.per_minutes)
                };
                return Err(Limited {
                    reason: format!(
                        "rate limit reached: at most {} calls every {minutes} for {agent}",
                        limit.calls
                    ),
                    rule: format!("agent \"{agent}\" › rate_limits #{}", i + 1),
                });
            }
        }
        Ok(())
    }

    /// Checks, and if every limit has room, counts the call.
    pub fn take(
        &mut self,
        agent: &str,
        limits: &[RateLimit],
        tool: &str,
        now_ms: u64,
    ) -> Result<(), Limited> {
        self.check(agent, limits, tool, now_ms)?;
        for (i, limit) in limits.iter().enumerate() {
            if limit.applies_to(tool) {
                self.recent(agent, i, limit, now_ms).push_back(now_ms);
            }
        }
        Ok(())
    }

    /// The calls still inside `limit`'s window. Older ones are dropped first.
    fn recent(
        &mut self,
        agent: &str,
        index: usize,
        limit: &RateLimit,
        now_ms: u64,
    ) -> &mut VecDeque<u64> {
        // `entry(..).or_default()` finds the queue, or makes an empty one:
        // like `map.computeIfAbsent(key, k -> new ArrayDeque<>())` in Java.
        let times = self.used.entry((agent.to_string(), index)).or_default();
        // `while let` keeps going as long as the pattern matches.
        while let Some(&oldest) = times.front() {
            if now_ms.saturating_sub(oldest) >= limit.window_ms() {
                times.pop_front();
            } else {
                break;
            }
        }
        times
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_a_minute() -> Vec<RateLimit> {
        vec![RateLimit {
            tools: vec!["files/read_text_file".to_string()],
            calls: 2,
            per_minutes: 1,
        }]
    }

    #[test]
    fn allows_up_to_the_limit_then_refuses() {
        let limits = two_a_minute();
        let mut limiter = RateLimiter::new();
        assert!(
            limiter
                .take("claude", &limits, "files/read_text_file", 0)
                .is_ok()
        );
        assert!(
            limiter
                .take("claude", &limits, "files/read_text_file", 10)
                .is_ok()
        );
        let limited = limiter
            .take("claude", &limits, "files/read_text_file", 20)
            .unwrap_err();
        assert_eq!(limited.rule, r#"agent "claude" › rate_limits #1"#);
        assert!(limited.reason.contains("at most 2 calls every minute"));
    }

    #[test]
    fn frees_up_once_the_window_passes() {
        let limits = two_a_minute();
        let mut limiter = RateLimiter::new();
        limiter
            .take("claude", &limits, "files/read_text_file", 0)
            .unwrap();
        limiter
            .take("claude", &limits, "files/read_text_file", 0)
            .unwrap();
        assert!(
            limiter
                .take("claude", &limits, "files/read_text_file", 60_000)
                .is_ok()
        );
    }

    #[test]
    fn other_tools_and_agents_are_not_counted() {
        let limits = two_a_minute();
        let mut limiter = RateLimiter::new();
        for _ in 0..5 {
            assert!(
                limiter
                    .take("claude", &limits, "files/list_directory", 0)
                    .is_ok()
            );
        }
        limiter
            .take("claude", &limits, "files/read_text_file", 0)
            .unwrap();
        limiter
            .take("claude", &limits, "files/read_text_file", 0)
            .unwrap();
        assert!(
            limiter
                .take("cursor", &limits, "files/read_text_file", 0)
                .is_ok()
        );
    }

    #[test]
    fn a_star_covers_every_tool() {
        let limits = vec![RateLimit {
            tools: vec!["*".to_string()],
            calls: 1,
            per_minutes: 5,
        }];
        let mut limiter = RateLimiter::new();
        limiter.take("claude", &limits, "a/b", 0).unwrap();
        assert!(limiter.check("claude", &limits, "c/d", 1).is_err());
    }
}
