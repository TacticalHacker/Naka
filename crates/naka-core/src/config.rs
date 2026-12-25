//! Reads Naka's settings from a TOML file, usually `naka.toml`.
//!
//! Every key is described in `docs/reference/config.md`. Why TOML, and why
//! unknown keys are an error, is in `docs/decisions/0007-config-format.md`.

use crate::plugins::PluginConfig;
use crate::secrets::{SecretSource, secret_name};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::paths::{expand_home, home_dir};
use crate::policy::AgentRule;
use crate::sandbox::{Network, SandboxKind, container_name, docker_command};

/// Everything Naka reads from its config file.
///
/// The derive does all the parsing work. Compare with TypeScript, where
/// `JSON.parse` gives you `any` and you hope it matches your interface: here
/// serde checks every field and type while it reads, and fails with a message
/// naming the line if the file doesn't fit this struct.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Naka's own settings, from the `[naka]` table. The whole table is
    /// optional: `#[serde(default)]` fills it in from `NakaSettings::default()`
    /// when it's missing.
    #[serde(default)]
    pub naka: NakaSettings,
    /// The MCP servers Naka starts and sits in front of, by server ID. In
    /// TOML each one is a `[servers.<id>]` table, such as `[servers.files]`.
    ///
    /// `BTreeMap` is a map that keeps its keys sorted, like Java's `TreeMap`.
    /// We use it instead of `HashMap` so servers always start, and tools
    /// always list, in the same order: alphabetical by server ID.
    pub servers: BTreeMap<String, ServerConfig>,
    /// Tokens Naka reads from its environment and hands to servers, by
    /// name, from the `[secrets]` table. Optional.
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretSource>,
    /// Rule plugins, from `[[plugins]]` blocks. Optional.
    #[serde(default)]
    pub plugins: Vec<PluginConfig>,
    /// One entry per `[[agents]]` block in the file.
    ///
    /// There's no `#[serde(default)]` here on purpose: a file with no
    /// `[[agents]]` at all is far more likely a mistake than a wish to block
    /// everything, so Naka refuses to start and says so.
    pub agents: Vec<AgentRule>,
}

/// The `[naka]` table: settings for Naka itself rather than for an agent or
/// a server.
///
/// `#[serde(default)]` on the struct means any key left out takes its value
/// from `NakaSettings::default()` below, so `[naka]` with just one key works.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NakaSettings {
    /// The agent every call is checked as, until agents get their own keys
    /// (milestone 2). Needs an `[[agents]]` block with this name.
    pub agent: String,
    /// Where the message log goes. Left out, Naka uses `/tmp/naka.log`
    /// (`naka.log` in the temp folder on Windows).
    pub log_file: Option<String>,
    /// How long a held call waits for the person's OK before Naka refuses
    /// it, in minutes.
    pub approval_timeout_minutes: u64,
    /// Where `naka serve` listens for agents over HTTP, as `address:port`.
    pub listen: String,
}

/// The values a missing `[naka]` key gets.
///
/// `Default` is a trait (like the `Clock` trait), with one method that
/// builds a "blank" value. Deriving it would give an empty agent name and
/// 0 minutes, so we write it by hand with sensible values instead.
impl Default for NakaSettings {
    fn default() -> NakaSettings {
        NakaSettings {
            agent: "claude".to_string(),
            log_file: None,
            approval_timeout_minutes: 10,
            listen: "127.0.0.1:8787".to_string(),
        }
    }
}

impl NakaSettings {
    /// The log file to write, with `~` expanded.
    pub fn log_path(&self) -> PathBuf {
        match &self.log_file {
            Some(file) => PathBuf::from(expand_arg(file, home_dir().as_deref())),
            None => default_log_path(),
        }
    }

    /// The approval time limit in milliseconds, the unit the gateway's
    /// clock uses.
    pub fn approval_timeout_ms(&self) -> u64 {
        self.approval_timeout_minutes * 60 * 1000
    }

    fn check(&self, agents: &[AgentRule]) -> Result<(), String> {
        let mut found = false;
        for rule in agents {
            if rule.agent == self.agent {
                found = true;
            }
        }
        if !found {
            return Err(format!(
                "[naka] agent = \"{}\", but there's no [[agents]] block with that name, so every call would be refused",
                self.agent
            ));
        }
        if !(1..=MAX_APPROVAL_MINUTES).contains(&self.approval_timeout_minutes) {
            return Err(format!(
                "[naka] approval_timeout_minutes must be 1 to {MAX_APPROVAL_MINUTES}"
            ));
        }
        if let Some(file) = &self.log_file
            && file.trim().is_empty()
        {
            return Err("[naka] log_file is empty; leave it out to use the default".to_string());
        }
        Ok(())
    }
}

/// A held call waits at most a day.
const MAX_APPROVAL_MINUTES: u64 = 24 * 60;

/// Where the message log goes when `[naka] log_file` isn't set:
/// `/tmp/naka.log` on macOS and Linux, and `naka.log` in the temp folder on
/// Windows, which has no `/tmp` (usually
/// `C:\Users\<you>\AppData\Local\Temp\naka.log`).
///
/// macOS keeps `/tmp/naka.log` rather than `temp_dir()`, because there
/// `temp_dir()` is a long per-user folder under `/var/folders`, and the docs
/// and the replay page's default both say `/tmp/naka.log`.
pub fn default_log_path() -> PathBuf {
    if cfg!(windows) {
        std::env::temp_dir().join("naka.log")
    } else {
        PathBuf::from("/tmp/naka.log")
    }
}

/// How to start one MCP server: the program and its arguments, exactly as
/// you'd type them in a terminal, split into a list.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub command: String,
    /// Optional; many servers need none. A leading `~/` in an argument is
    /// turned into your home folder (`USERPROFILE` on Windows), because Naka starts the server
    /// directly, without a shell that would normally do that for you.
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional. `"docker"` runs the server inside a Docker container (see
    /// `sandbox.rs`). Left out, the server runs straight on your computer.
    pub sandbox: Option<SandboxKind>,
    /// The Docker image to run the server in. Needed with `sandbox`.
    pub sandbox_image: Option<String>,
    /// The only folders the boxed server can see. Each appears inside the
    /// box at the same path as outside.
    #[serde(default)]
    pub sandbox_folders: Vec<String>,
    /// `"none"` (the default) or `"bridge"` for internet access.
    pub sandbox_network: Option<Network>,
    /// Environment variables for this server. A value of `secret:<name>`
    /// is filled in from `[secrets]`. Optional.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl ServerConfig {
    /// What Naka actually runs for this server: the server's own command,
    /// or, with a sandbox, the `docker run` command that starts it in a box.
    /// `run_id` goes into the container's name.
    /// The names in this server's `env` table, without their values.
    pub fn env_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for name in self.env.keys() {
            names.push(name.clone());
        }
        names
    }

    pub fn launch_line(&self, run_id: u64, id: &str) -> Vec<String> {
        let server_command = self.command_line();
        // `match` on the Option<SandboxKind>: no box, or a Docker box. The
        // second arm needs the image too; `validate` already made sure
        // there is one, so `unwrap_or_default` never actually kicks in.
        match self.sandbox {
            None => server_command,
            // Docker or gVisor: both are a `docker run`.
            Some(kind) => {
                let home = home_dir();
                let mut folders = Vec::new();
                for folder in &self.sandbox_folders {
                    folders.push(expand_arg(folder, home.as_deref()));
                }
                docker_command(
                    kind,
                    &container_name(run_id, id),
                    self.sandbox_image.as_deref().unwrap_or_default(),
                    self.sandbox_network.unwrap_or_default(),
                    &folders,
                    &self.env_names(),
                    &server_command,
                )
            }
        }
    }

    /// Checks the sandbox lines of one server.
    fn check_sandbox(&self, id: &str) -> Result<(), String> {
        let has_box_settings = self.sandbox_image.is_some()
            || !self.sandbox_folders.is_empty()
            || self.sandbox_network.is_some();
        if self.sandbox.is_none() {
            if has_box_settings {
                return Err(format!(
                    "server `{id}` has sandbox_ settings but no `sandbox = \"docker\"` line, so they would do nothing"
                ));
            }
            return Ok(());
        }
        if self.sandbox == Some(SandboxKind::Gvisor) && !cfg!(target_os = "linux") {
            return Err(format!(
                "server `{id}`: sandbox = \"gvisor\" works on Linux only; use \"docker\" here"
            ));
        }
        match &self.sandbox_image {
            Some(image) if !image.trim().is_empty() => {}
            _ => {
                return Err(format!(
                    "server `{id}` runs in a sandbox, so it needs `sandbox_image`: the Docker image that has the server in it"
                ));
            }
        }
        // Windows paths like C:\Work can't appear at the same path inside a
        // Linux container, so folders aren't supported there yet.
        if cfg!(windows) && !self.sandbox_folders.is_empty() {
            return Err(format!(
                "server `{id}`: sandbox_folders doesn't work on Windows yet"
            ));
        }
        for folder in &self.sandbox_folders {
            if !folder.starts_with('/') && !folder.starts_with("~/") {
                return Err(format!(
                    "server `{id}`: sandbox folder `{folder}` must start with `/` or `~/`"
                ));
            }
        }
        Ok(())
    }
    /// The command and its arguments, ready to start: program first, with
    /// a leading `~/` turned into the home folder in each part.
    pub fn command_line(&self) -> Vec<String> {
        let home = home_dir();
        let mut parts = Vec::with_capacity(1 + self.args.len());
        parts.push(expand_arg(&self.command, home.as_deref()));
        for arg in &self.args {
            parts.push(expand_arg(arg, home.as_deref()));
        }
        parts
    }
}

/// One part of a command, with `~` expanded if it starts with one. If there
/// is no home folder to use, the part stays as it was.
pub(crate) fn expand_arg(arg: &str, home: Option<&OsStr>) -> String {
    match expand_home(arg, home) {
        Some(path) => path.display().to_string(),
        None => arg.to_string(),
    }
}

/// Longest server ID allowed. ADR 0006 keeps IDs short, so `<id>__<tool>`
/// still fits the 64 characters AI models accept for a tool name.
const MAX_SERVER_ID_LEN: usize = 20;

/// Everything that can go wrong while loading the config.
///
/// In Java you'd throw `IOException` or a parse exception and catch them
/// somewhere up the stack. Rust has no exceptions: a function that can fail
/// returns `Result<T, E>`, and `E` is usually an enum like this one, listing
/// every way it can fail. The caller must handle each case (or pass it on
/// with `?`), so a failure can't slip past unnoticed.
///
/// The `#[error("...")]` lines come from the `thiserror` crate. Each one is
/// the sentence Naka prints for that case, and `#[source]` marks the error
/// underneath (Java's `getCause()`). Together they write the `Display` and
/// `std::error::Error` code we used to write by hand: the same output, a
/// third of the code. `{source}` in the text uses the inner error's own
/// message, so toml's line and column come through.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file couldn't be read: missing, no permission, and so on.
    #[error("could not read config file {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The file isn't valid TOML, or doesn't match the shape Naka expects.
    #[error("config file {} is not valid:\n{source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    /// The file parsed, but something in it doesn't make sense.
    #[error("config file {} has a problem: {problem}", path.display())]
    Invalid { path: PathBuf, problem: String },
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
        if self.servers.is_empty() {
            return Err(
                "add at least one [servers.<id>] table, so Naka has a server to sit in front of"
                    .to_string(),
            );
        }
        // `iter()` on a map gives (key, value) pairs, like `Object.entries`.
        for (id, server) in &self.servers {
            check_server_id(id)?;
            server.check_sandbox(id)?;
            for (key, value) in &server.env {
                if key.is_empty() || key.contains('=') {
                    return Err(format!(
                        "server `{id}`: `{key}` isn't a valid environment variable name"
                    ));
                }
                if let Some(name) = secret_name(value)
                    && !self.secrets.contains_key(name)
                {
                    return Err(format!(
                        "server `{id}`: env `{key}` uses secret `{name}`, but there's no `{name}` in [secrets]"
                    ));
                }
            }
        }

        self.naka.check(&self.agents)?;

        let mut names = HashSet::new();
        for plugin in &self.plugins {
            if plugin.name.is_empty() || !names.insert(plugin.name.as_str()) {
                return Err(format!(
                    "every [[plugins]] block needs its own name; `{}` is empty or used twice",
                    plugin.name
                ));
            }
            if plugin.tools.is_empty() {
                return Err(format!(
                    "plugin `{}` needs at least one tool in `tools` (or \"*\")",
                    plugin.name
                ));
            }
            for tool in &plugin.tools {
                if tool != "*" {
                    self.check_tool_key(&format!("plugin {}", plugin.name), "tools", tool)?;
                }
            }
        }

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
            // Every tool a rule names must look like `<server ID>/<tool>`,
            // with a server that exists. A typo here would otherwise make a
            // rule that can never match.
            for tool in &rule.allowed_tools {
                self.check_tool_key(&rule.agent, "allowed_tools", tool)?;
            }
            for tool in &rule.needs_approval {
                self.check_tool_key(&rule.agent, "needs_approval", tool)?;
            }
            for path_rule in &rule.path_rules {
                for tool in &path_rule.tools {
                    self.check_tool_key(&rule.agent, "path_rules.tools", tool)?;
                }
                path_rule
                    .validate(&rule.allowed_tools)
                    .map_err(|problem| format!("agent `{}`: {problem}", rule.agent))?;
            }
            for limit in &rule.rate_limits {
                if limit.tools.is_empty() {
                    return Err(format!(
                        "agent `{}`: a rate limit needs at least one tool in `tools` (or \"*\")",
                        rule.agent
                    ));
                }
                for tool in &limit.tools {
                    if tool != "*" {
                        self.check_tool_key(&rule.agent, "rate_limits.tools", tool)?;
                    }
                }
                if limit.calls == 0 || limit.per_minutes == 0 || limit.per_minutes > 1440 {
                    return Err(format!(
                        "agent `{}`: a rate limit needs `calls` of at least 1 and `per_minutes` from 1 to 1440",
                        rule.agent
                    ));
                }
            }
        }
        Ok(())
    }

    /// Checks one tool name in a rule: `files/read_text_file` is fine when
    /// there is a `[servers.files]` table.
    fn check_tool_key(&self, agent: &str, list: &str, key: &str) -> Result<(), String> {
        // `split_once` cuts a string at the first `/`, giving back both
        // halves, or None if there's no `/`. Like `key.split("/", 2)` in JS,
        // but it hands you exactly two parts or nothing.
        let Some((server, tool)) = key.split_once('/') else {
            return Err(format!(
                "agent `{agent}`: `{key}` in {list} needs its server, like `files/{key}`"
            ));
        };
        if tool.is_empty() {
            return Err(format!(
                "agent `{agent}`: `{key}` in {list} has no tool name after the `/`"
            ));
        }
        if !self.servers.contains_key(server) {
            return Err(format!(
                "agent `{agent}`: `{key}` in {list} names server `{server}`, but there's no [servers.{server}] table"
            ));
        }
        Ok(())
    }
}

/// A server ID may use lowercase letters, digits and hyphens, up to 20
/// characters (ADR 0006). No underscores, because `__` separates the ID
/// from the tool name in what the agent sees.
pub fn check_server_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_SERVER_ID_LEN {
        return Err(format!(
            "server ID `{id}` must be 1 to {MAX_SERVER_ID_LEN} characters long"
        ));
    }
    // `chars()` walks the text one character at a time. A plain `for` loop
    // reads like Java's `for (char c : id.toCharArray())`.
    for c in id.chars() {
        let allowed = c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !allowed {
            return Err(format!(
                "server ID `{id}` may only use lowercase letters, digits and hyphens (found `{c}`)"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same text as `naka.example.toml` at the top of the repo.
    /// `include_str!` pastes a file's contents in at compile time, so this
    /// test breaks if someone changes the example into something invalid.
    const EXAMPLE: &str = include_str!("../../../naka.example.toml");

    /// Every test below starts with this server table, so the agent rules
    /// have a server to point at.
    const SERVERS: &str = r#"
        [servers.files]
        command = "pnpm"
        args = ["dlx", "@modelcontextprotocol/server-filesystem", "/work"]
    "#;

    /// The server table plus `rest`, parsed and checked.
    fn parse(rest: &str) -> Result<Config, String> {
        let text = format!("{SERVERS}\n{rest}");
        let config = Config::from_toml(&text).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    #[test]
    fn reads_the_example_file() {
        let config = Config::from_toml(EXAMPLE).expect("example should parse");
        assert_eq!(config.validate(), Ok(()));
        assert_eq!(config.servers.len(), 2);
        assert!(config.servers.contains_key("files"));
        assert_eq!(config.agents[0].agent, "claude");
        assert!(
            config.agents[0]
                .allowed_tools
                .contains(&"files/list_directory".to_string())
        );
        assert_eq!(config.agents[0].path_rules.len(), 1);
    }

    #[test]
    fn rejects_a_tool_without_its_server() {
        let problem = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["list_directory"]
        "#,
        )
        .unwrap_err();
        assert!(
            problem.contains("files/list_directory"),
            "problem was: {problem}"
        );
    }

    #[test]
    fn rejects_a_tool_on_an_unknown_server() {
        let problem = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["github/search"]
        "#,
        )
        .unwrap_err();
        assert!(
            problem.contains("[servers.github]"),
            "problem was: {problem}"
        );
    }

    #[test]
    fn rejects_a_file_with_no_servers() {
        let text = r#"
            [[agents]]
            agent = "claude"
            allowed_tools = []
        "#;
        assert!(Config::from_toml(text).is_err(), "servers is required");
    }

    #[test]
    fn reads_a_sandboxed_server() {
        let config = parse_servers(
            r#"
            [servers.box]
            command = "mcp-server-filesystem"
            args = ["/work"]
            sandbox = "docker"
            sandbox_image = "naka-files"
            sandbox_folders = ["/work"]
        "#,
        )
        .unwrap();
        let line = config.servers["box"].launch_line(7, "box").join(" ");
        assert!(
            line.starts_with("docker run --rm -i --name naka-7-box --network none"),
            "{line}"
        );
        assert!(
            line.ends_with("naka-files mcp-server-filesystem /work"),
            "{line}"
        );
    }

    #[test]
    fn a_sandbox_needs_an_image() {
        let problem = parse_servers(
            r#"
            [servers.box]
            command = "x"
            sandbox = "docker"
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("sandbox_image"), "{problem}");
    }

    #[test]
    fn sandbox_settings_need_a_sandbox() {
        let problem = parse_servers(
            r#"
            [servers.box]
            command = "x"
            sandbox_network = "bridge"
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("sandbox = "), "{problem}");
    }

    #[test]
    fn rejects_an_unknown_sandbox() {
        let problem = parse_servers(
            r#"
            [servers.box]
            command = "x"
            sandbox = "vagrant"
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("vagrant"), "{problem}");
    }

    /// Server tables of a test's own, plus an agent with no tools.
    fn parse_servers(servers: &str) -> Result<Config, String> {
        let text = format!("{servers}\n[[agents]]\nagent = \"claude\"\nallowed_tools = []\n");
        let config = Config::from_toml(&text).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    #[test]
    fn naka_settings_have_defaults() {
        let config = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = []
        "#,
        )
        .unwrap();
        assert_eq!(config.naka.agent, "claude");
        assert_eq!(config.naka.approval_timeout_ms(), 10 * 60 * 1000);
        assert_eq!(config.naka.log_path(), default_log_path());
    }

    #[test]
    fn reads_naka_settings() {
        // `[naka]` goes before the servers here only to show the order of
        // tables doesn't matter in TOML.
        let text = format!(
            "{}\n{SERVERS}",
            r#"
            [naka]
            agent = "reviewer"
            log_file = "/var/log/naka.log"
            approval_timeout_minutes = 2

            [[agents]]
            agent = "reviewer"
            allowed_tools = []
        "#
        );
        let config = Config::from_toml(&text).unwrap();
        assert_eq!(config.validate(), Ok(()));
        assert_eq!(config.naka.agent, "reviewer");
        assert_eq!(config.naka.log_path(), PathBuf::from("/var/log/naka.log"));
        assert_eq!(config.naka.approval_timeout_ms(), 2 * 60 * 1000);
    }

    #[test]
    fn the_agent_needs_a_block() {
        let problem = parse(
            r#"
            [naka]
            agent = "cursor"

            [[agents]]
            agent = "claude"
            allowed_tools = []
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("cursor"), "{problem}");
    }

    #[test]
    fn rejects_a_zero_approval_timeout() {
        let problem = parse(
            r#"
            [naka]
            approval_timeout_minutes = 0

            [[agents]]
            agent = "claude"
            allowed_tools = []
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("approval_timeout_minutes"), "{problem}");
    }

    #[test]
    fn checks_server_ids() {
        assert_eq!(check_server_id("jira-cloud"), Ok(()));
        assert!(check_server_id("my_server").is_err(), "underscore");
        assert!(check_server_id("Files").is_err(), "capital letter");
        assert!(check_server_id("").is_err(), "empty");
        assert!(
            check_server_id("a-very-long-server-id-x").is_err(),
            "too long"
        );
    }

    #[test]
    fn rejects_a_path_rule_for_a_tool_that_is_not_allowed() {
        let problem = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["files/list_directory"]

            [[agents.path_rules]]
            tools = ["files/read_text_file"]
            arguments = ["path"]
            allow_under = ["~/work"]
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("read_text_file"), "problem was: {problem}");
    }

    #[test]
    fn rejects_a_misspelled_key_in_a_path_rule() {
        let error = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["files/read_text_file"]

            [[agents.path_rules]]
            tools = ["files/read_text_file"]
            arguments = ["path"]
            allow_undr = ["/work"]
        "#,
        )
        .unwrap_err();
        assert!(error.contains("allow_undr"), "message was: {error}");
    }

    #[test]
    fn needs_approval_is_optional() {
        // `r#"..."#` is a raw string: no escaping needed for the quotes inside.
        let config = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["files/list_directory"]
        "#,
        )
        .unwrap();
        assert!(config.agents[0].needs_approval.is_empty());
    }

    #[test]
    fn rejects_a_misspelled_key() {
        let error = parse(
            r#"
            [[agents]]
            agent = "claude"
            alowed_tools = ["files/list_directory"]
        "#,
        )
        .unwrap_err();
        // The message names the bad key, so the user can find it.
        assert!(error.contains("alowed_tools"), "message was: {error}");
    }

    #[test]
    fn rejects_a_file_with_no_agents() {
        assert!(parse("").is_err());
    }

    #[test]
    fn rejects_the_same_agent_twice() {
        let problem = parse(
            r#"
            [[agents]]
            agent = "claude"
            allowed_tools = ["files/list_directory"]

            [[agents]]
            agent = "claude"
            allowed_tools = ["files/read_text_file"]
        "#,
        )
        .unwrap_err();
        assert!(problem.contains("more than one"), "problem was: {problem}");
    }

    #[test]
    fn expands_home_in_server_arguments() {
        let home = Some(OsStr::new("/home/ada"));
        // Built with `join` so it uses this platform's separator: on Windows
        // the result is `/home/ada\Documents`.
        let documents = Path::new("/home/ada").join("Documents");
        assert_eq!(
            expand_arg("~/Documents", home),
            documents.display().to_string()
        );
        assert_eq!(expand_arg("-y", home), "-y");
        assert_eq!(expand_arg("~/x", None), "~/x");
    }

    #[test]
    fn load_names_the_missing_file() {
        let error = Config::load(Path::new("/no/such/naka.toml")).unwrap_err();
        assert!(matches!(error, ConfigError::Read { .. }));
        assert!(error.to_string().contains("/no/such/naka.toml"));
    }
}
