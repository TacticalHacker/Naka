//! Reads Naka's settings from a TOML file, usually `naka.toml`.
//!
//! Every key is described in `docs/reference/config.md`. Why TOML, and why
//! unknown keys are an error, is in `docs/decisions/0007-config-format.md`.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::policy::AgentRule;

/// Everything Naka reads from its config file.
///
/// The derive does all the parsing work. Compare with TypeScript, where
/// `JSON.parse` gives you `any` and you hope it matches your interface: here
/// serde checks every field and type while it reads, and fails with a message
/// naming the line if the file doesn't fit this struct.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// One entry per `[[agents]]` block in the file.
    ///
    /// There's no `#[serde(default)]` here on purpose: a file with no
    /// `[[agents]]` at all is far more likely a mistake than a wish to block
    /// everything, so Naka refuses to start and says so.
    pub agents: Vec<AgentRule>,
}

/// Everything that can go wrong while loading the config.
///
/// In Java you'd throw `IOException` or a parse exception and catch them
/// somewhere up the stack. Rust has no exceptions: a function that can fail
/// returns `Result<T, E>`, and `E` is usually an enum like this one, listing
/// every way it can fail. The caller must handle each case (or pass it on
/// with `?`), so a failure can't slip past unnoticed.
#[derive(Debug)]
pub enum ConfigError {
    /// The file couldn't be read: missing, no permission, and so on.
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The file isn't valid TOML, or doesn't match the shape Naka expects.
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    /// The file parsed, but something in it doesn't make sense.
    Invalid { path: PathBuf, problem: String },
}

// The sentence Naka prints when it refuses to start. `{}` uses the inner
// error's own Display, so toml's message (with line and column) comes through.
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Read { path, source } => {
                write!(f, "could not read config file {}: {source}", path.display())
            }
            ConfigError::Parse { path, source } => {
                write!(f, "config file {} is not valid:\n{source}", path.display())
            }
            ConfigError::Invalid { path, problem } => {
                write!(f, "config file {} has a problem: {problem}", path.display())
            }
        }
    }
}

// `source()` is the Rust version of Java's `getCause()`: it lets other code
// walk down to the original io or toml error if it wants the details.
impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Read { source, .. } => Some(source),
            ConfigError::Parse { source, .. } => Some(source),
            ConfigError::Invalid { .. } => None,
        }
    }
}

impl Config {
    /// Reads, parses and checks the config file at `path`.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        // `map_err` turns the io::Error into our own ConfigError (adding the
        // path, which io::Error doesn't include). Then `?` means: if this is
        // an Err, return it from `load` right now; if it's Ok, unwrap it and
        // carry on. It replaces Java's try/catch-and-rethrow in one character.
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;

        let config = Config::from_toml(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;

        config.validate().map_err(|problem| ConfigError::Invalid {
            path: path.to_path_buf(),
            problem,
        })?;

        Ok(config)
    }

    /// Parses config text without touching the disk. Kept separate from
    /// `load` so tests can feed it a string.
    pub fn from_toml(text: &str) -> Result<Config, toml::de::Error> {
        // The `Config` type on the left tells `toml::from_str` what to build.
        // Like Java generics, but Rust works the type out from where the
        // result goes, so you rarely write `toml::from_str::<Config>(...)`.
        toml::from_str(text)
    }

    /// Checks things serde can't: rules that parse fine but would behave in
    /// a surprising way. Returns a plain sentence describing the first problem.
    fn validate(&self) -> Result<(), String> {
        // `policy::check` stops at the first rule whose name matches, so a
        // second block for the same agent would be silently ignored. Refuse
        // it instead: a security config shouldn't have rules that do nothing.
        let mut seen = HashSet::new();
        for rule in &self.agents {
            // `insert` returns false when the value was already in the set.
            if !seen.insert(rule.agent.as_str()) {
                return Err(format!(
                    "agent `{}` has more than one [[agents]] block; merge them into one",
                    rule.agent
                ));
            }
            for path_rule in &rule.path_rules {
                path_rule
                    .validate(&rule.allowed_tools)
                    .map_err(|problem| format!("agent `{}`: {problem}", rule.agent))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same text as `naka.example.toml` at the top of the repo.
    /// `include_str!` pastes a file's contents in at compile time, so this
    /// test breaks if someone changes the example into something invalid.
    const EXAMPLE: &str = include_str!("../../../naka.example.toml");

    #[test]
    fn reads_the_example_file() {
        let config = Config::from_toml(EXAMPLE).expect("example should parse");
        assert!(config.validate().is_ok());
        assert_eq!(config.agents.len(), 1);
        assert_eq!(config.agents[0].agent, "claude");
        assert!(
            config.agents[0]
                .allowed_tools
                .contains(&"list_directory".to_string())
        );
        assert_eq!(config.agents[0].path_rules.len(), 1);
    }

    #[test]
    fn rejects_a_path_rule_for_a_tool_that_is_not_allowed() {
        let text = r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["list_directory"]

            [[agents.path_rules]]
            tools = ["read_text_file"]
            arguments = ["path"]
            allow_under = ["/work"]
        "#;
        let config = Config::from_toml(text).unwrap();
        let problem = config.validate().unwrap_err();
        assert!(problem.contains("read_text_file"), "problem was: {problem}");
    }

    #[test]
    fn rejects_a_misspelled_key_in_a_path_rule() {
        let text = r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["read_text_file"]

            [[agents.path_rules]]
            tools = ["read_text_file"]
            arguments = ["path"]
            allow_undr = ["/work"]
        "#;
        let error = Config::from_toml(text).unwrap_err().to_string();
        assert!(error.contains("allow_undr"), "message was: {error}");
    }

    #[test]
    fn needs_approval_is_optional() {
        let text = r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["list_directory"]
        "#;
        // `r#"..."#` is a raw string: no escaping needed for the quotes inside.
        let config = Config::from_toml(text).unwrap();
        assert!(config.agents[0].needs_approval.is_empty());
    }

    #[test]
    fn rejects_a_misspelled_key() {
        let text = r#"
            [[agents]]
            agent = "claude"
            alowed_tools = ["list_directory"]
        "#;
        let error = Config::from_toml(text).unwrap_err().to_string();
        // The message names the bad key, so the user can find it.
        assert!(error.contains("alowed_tools"), "message was: {error}");
    }

    #[test]
    fn rejects_a_file_with_no_agents() {
        assert!(Config::from_toml("").is_err());
    }

    #[test]
    fn rejects_the_same_agent_twice() {
        let text = r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["list_directory"]

            [[agents]]
            agent = "claude"
            allowed_tools = ["read_text_file"]
        "#;
        let config = Config::from_toml(text).unwrap();
        let problem = config.validate().unwrap_err();
        assert!(problem.contains("more than one"), "problem was: {problem}");
    }

    #[test]
    fn load_names_the_missing_file() {
        let error = Config::load(Path::new("/no/such/naka.toml")).unwrap_err();
        assert!(matches!(error, ConfigError::Read { .. }));
        assert!(error.to_string().contains("/no/such/naka.toml"));
    }
}
