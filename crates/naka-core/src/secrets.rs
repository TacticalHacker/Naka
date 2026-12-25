//! Secrets: tokens Naka gives to servers, so agents never hold them.
//!
//! ```toml
//! [secrets]
//! github = { env = "GITHUB_TOKEN" }        # read from Naka's environment at start-up
//!
//! [servers.github]
//! command = "github-mcp-server"
//! env = { GITHUB_PERSONAL_ACCESS_TOKEN = "secret:github" }
//! ```
//!
//! At start-up Naka reads each secret from the environment variable named
//! in `[secrets]`. Each server gets only the secrets its `env` names, and
//! none of the variables they came from, so one server can't read another
//! server's token. Wherever a secret's value shows up in the log or in an
//! answer to the agent, Naka writes `[secret:github]` instead.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::config::ServerConfig;

/// Where one secret comes from, as written in `[secrets]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretSource {
    /// The environment variable that holds it.
    pub env: String,
}

/// What a server's `env` value says: a plain value, or `secret:<name>`.
pub fn secret_name(value: &str) -> Option<&str> {
    value.strip_prefix("secret:")
}

/// Shortest secret Naka masks. Masking a two-letter value would scramble
/// ordinary text everywhere it appeared.
const MIN_MASKED_LEN: usize = 4;

/// The secrets, read at start-up.
#[derive(Default)]
pub struct Secrets {
    /// Name to value, such as `github` to the token.
    values: BTreeMap<String, String>,
    /// Every environment variable a secret came from. Servers don't get
    /// these, unless their own `env` asks for the secret.
    sources: Vec<String>,
}

impl Secrets {
    /// Reads every secret in `sources`. `lookup` reads one environment
    /// variable; the real program passes `std::env::var`, tests pass a map.
    /// `Err` is `(secret name, variable)` for the first one that's missing.
    pub fn load(
        sources: &BTreeMap<String, SecretSource>,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Secrets, (String, String)> {
        let mut secrets = Secrets::default();
        for (name, source) in sources {
            match lookup(&source.env) {
                Some(value) if !value.is_empty() => {
                    secrets.values.insert(name.clone(), value);
                }
                _ => return Err((name.clone(), source.env.clone())),
            }
            secrets.sources.push(source.env.clone());
        }
        Ok(secrets)
    }

    /// The environment for one server: its `env` table with every
    /// `secret:<name>` swapped for the secret's value.
    pub fn server_env(&self, server: &ServerConfig) -> Vec<(String, String)> {
        let mut env = Vec::new();
        for (key, value) in &server.env {
            let resolved = match secret_name(value) {
                // `validate` already checked the name exists.
                Some(name) => self.values.get(name).cloned().unwrap_or_default(),
                None => value.clone(),
            };
            env.push((key.clone(), resolved));
        }
        env
    }

    /// The variables to take out of every server's environment.
    pub fn source_variables(&self) -> &[String] {
        &self.sources
    }

    /// `text` with every secret's value replaced by `[secret:<name>]`.
    pub fn mask(&self, text: &str) -> String {
        let mut masked = text.to_string();
        for (name, value) in &self.values {
            if value.len() >= MIN_MASKED_LEN && masked.contains(value.as_str()) {
                masked = masked.replace(value.as_str(), &format!("[secret:{name}]"));
            }
        }
        masked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> BTreeMap<String, SecretSource> {
        let mut sources = BTreeMap::new();
        sources.insert(
            "github".to_string(),
            SecretSource {
                env: "GITHUB_TOKEN".to_string(),
            },
        );
        sources
    }

    fn lookup(name: &str) -> Option<String> {
        if name == "GITHUB_TOKEN" {
            Some("ghp_abc123".to_string())
        } else {
            None
        }
    }

    #[test]
    fn reads_secrets_and_masks_them() {
        let secrets = Secrets::load(&sources(), lookup).unwrap();
        assert_eq!(secrets.source_variables(), ["GITHUB_TOKEN"]);
        assert_eq!(
            secrets.mask(r#"{"token":"ghp_abc123"}"#),
            r#"{"token":"[secret:github]"}"#
        );
    }

    #[test]
    fn a_missing_variable_is_an_error() {
        let result = Secrets::load(&sources(), |_| None);
        assert_eq!(
            result.err(),
            Some(("github".to_string(), "GITHUB_TOKEN".to_string()))
        );
    }

    #[test]
    fn a_server_gets_only_the_secrets_it_names() {
        let secrets = Secrets::load(&sources(), lookup).unwrap();
        let mut server: ServerConfig = toml::from_str("command = 'x'").unwrap();
        server
            .env
            .insert("TOKEN".to_string(), "secret:github".to_string());
        server
            .env
            .insert("MODE".to_string(), "read-only".to_string());
        let env = secrets.server_env(&server);
        assert_eq!(
            env,
            [
                ("MODE".to_string(), "read-only".to_string()),
                ("TOKEN".to_string(), "ghp_abc123".to_string())
            ]
        );
    }
}
