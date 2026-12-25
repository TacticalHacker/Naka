//! Rule plugins: your own checks, written in any language that compiles to
//! WebAssembly, run on every matching tool call (ADR 0002).
//!
//! ```toml
//! [[plugins]]
//! name = "company-mail"
//! file = "plugins/company-mail/target/wasm32-unknown-unknown/release/company_mail.wasm"
//! tools = ["mail/send_email"]               # or ["*"]
//! config = { domains = "example.com" }      # handed to the plugin
//! ```
//!
//! A plugin runs after the `naka.toml` rules, only on calls they let
//! through, and can only make the answer stricter: deny, or ask a person.
//! It runs in Extism's sandbox (on Wasmtime) with no files, no network, a
//! time limit and a memory limit. If it fails in any way, the call is
//! denied ("fail closed"). The interface is in
//! docs/architecture/plugin-interface.md.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use extism::{Manifest, Plugin, Wasm};
use serde::Deserialize;
use serde_json::{Value, json};

/// The version of the JSON a plugin gets. Raised only for a change old
/// plugins couldn't cope with.
pub const INTERFACE_VERSION: u64 = 1;

/// How long one plugin may take on one call.
const TIME_LIMIT: Duration = Duration::from_millis(100);

/// How much memory a plugin may use: 256 pages of 64 KiB, so 16 MiB.
const MEMORY_PAGES: u32 = 256;

/// One `[[plugins]]` block in naka.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginConfig {
    pub name: String,
    /// The `.wasm` file. A leading `~/` means your home folder.
    pub file: String,
    /// Which calls it sees, as `server/tool`, or `"*"` for every call.
    pub tools: Vec<String>,
    /// Settings handed to the plugin once, at start-up. Optional.
    #[serde(default)]
    pub config: BTreeMap<String, String>,
}

impl PluginConfig {
    fn applies_to(&self, tool: &str) -> bool {
        for covered in &self.tools {
            if covered == "*" || covered == tool {
                return true;
            }
        }
        false
    }
}

/// One call, as a check sees it.
pub struct CallInfo<'a> {
    pub agent: &'a str,
    pub server: &'a str,
    pub tool: &'a str,
    pub arguments: &'a Value,
    pub time_ms: u64,
}

/// What the checks decided about a call.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Deny { reason: String, rule: String },
    Ask { reason: String, rule: String },
}

/// Something that can check a call: the real plugins, or a fake in tests.
/// The gateway only knows this trait, not Extism.
pub trait CallCheck {
    fn check(&mut self, call: &CallInfo) -> Verdict;
}

/// The plugins from naka.toml, loaded and ready.
pub struct Plugins {
    loaded: Vec<(PluginConfig, Plugin)>,
}

impl Plugins {
    /// Loads every plugin. `Err` is `(plugin name, what went wrong)`.
    pub fn load(configs: &[PluginConfig]) -> Result<Plugins, (String, String)> {
        let home = crate::paths::home_dir();
        let mut loaded = Vec::new();
        for config in configs {
            let path = PathBuf::from(crate::config::expand_arg(&config.file, home.as_deref()));
            if !path.is_file() {
                return Err((
                    config.name.clone(),
                    format!("no file at {}", path.display()),
                ));
            }
            let mut manifest = Manifest::new([Wasm::file(&path)])
                .with_timeout(TIME_LIMIT)
                .with_memory_max(MEMORY_PAGES);
            for (key, value) in &config.config {
                manifest = manifest.with_config_key(key, value);
            }
            // `false`: no WASI, so the plugin gets no files, clock, or
            // environment, only what Naka passes in.
            match Plugin::new(&manifest, [], false) {
                Ok(plugin) => loaded.push((config.clone(), plugin)),
                Err(e) => return Err((config.name.clone(), e.to_string())),
            }
        }
        Ok(Plugins { loaded })
    }

    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty()
    }
}

impl CallCheck for Plugins {
    fn check(&mut self, call: &CallInfo) -> Verdict {
        let key = format!("{}/{}", call.server, call.tool);
        let input = json!({
            "interface": INTERFACE_VERSION,
            "agent": call.agent,
            "server": call.server,
            "tool": call.tool,
            "arguments": call.arguments,
            "time_ms": call.time_ms,
        })
        .to_string();
        let mut ask = None;
        for (config, plugin) in &mut self.loaded {
            if !config.applies_to(&key) {
                continue;
            }
            let rule = format!("plugin \"{}\"", config.name);
            let output = match plugin.call::<&str, String>("check", &input) {
                Ok(output) => output,
                Err(e) => {
                    // A crash, a time-out, too much memory: all a no.
                    return Verdict::Deny {
                        reason: format!("plugin {} failed: {e}", config.name),
                        rule,
                    };
                }
            };
            match read_answer(&output) {
                Ok(Answer::Allow) => {}
                Ok(Answer::Deny(reason)) => return Verdict::Deny { reason, rule },
                Ok(Answer::Ask(reason)) => {
                    if ask.is_none() {
                        ask = Some(Verdict::Ask { reason, rule });
                    }
                }
                Err(problem) => {
                    return Verdict::Deny {
                        reason: format!(
                            "plugin {} gave an answer Naka can't read: {problem}",
                            config.name
                        ),
                        rule,
                    };
                }
            }
        }
        ask.unwrap_or(Verdict::Allow)
    }
}

/// A plugin's answer, read from its JSON.
#[derive(Debug, PartialEq)]
enum Answer {
    Allow,
    Deny(String),
    Ask(String),
}

fn read_answer(output: &str) -> Result<Answer, String> {
    let Ok(answer) = serde_json::from_str::<Value>(output) else {
        return Err("not JSON".to_string());
    };
    let reason = answer["reason"].as_str().unwrap_or("").to_string();
    match answer["decision"].as_str() {
        Some("allow") => Ok(Answer::Allow),
        Some("deny") | Some("needs_approval") if reason.is_empty() => {
            Err("a deny or needs_approval answer needs a reason".to_string())
        }
        Some("deny") => Ok(Answer::Deny(reason)),
        Some("needs_approval") => Ok(Answer::Ask(reason)),
        _ => Err("decision must be allow, deny or needs_approval".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_three_answers() {
        assert_eq!(read_answer(r#"{"decision":"allow"}"#), Ok(Answer::Allow));
        assert_eq!(
            read_answer(r#"{"decision":"deny","reason":"no"}"#),
            Ok(Answer::Deny("no".to_string()))
        );
        assert_eq!(
            read_answer(r#"{"decision":"needs_approval","reason":"big"}"#),
            Ok(Answer::Ask("big".to_string()))
        );
    }

    #[test]
    fn anything_else_is_an_error() {
        assert!(read_answer("yes").is_err());
        assert!(read_answer(r#"{"decision":"maybe"}"#).is_err());
        assert!(
            read_answer(r#"{"decision":"deny"}"#).is_err(),
            "a deny needs a reason"
        );
    }

    #[test]
    fn a_missing_file_stops_loading() {
        let config = PluginConfig {
            name: "gone".to_string(),
            file: "/no/such/plugin.wasm".to_string(),
            tools: vec!["*".to_string()],
            config: BTreeMap::new(),
        };
        let Err((name, _)) = Plugins::load(&[config]) else {
            panic!("a missing file must be an error");
        };
        assert_eq!(name, "gone");
    }
}
