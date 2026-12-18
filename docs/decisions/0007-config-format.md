# 0007. Write the config file in TOML

- **Status:** Proposed
- **Date:** 2026-12-18
- **Deciders:** Roshan, Nikhil (to agree)

## Context

Naka is set up with one file ([design principles](../architecture/overview.md#design-principles)). In milestone 1 it lists the upstream servers. Later it grows to hold agents, allow-lists, rate limits, secret references and plugins. People will write it by hand, review it in pull requests, and want to leave comments explaining why a rule exists.

What we found (checked 2026-12-18):

- **TOML** is the format Rust projects already use (`Cargo.toml`). The `toml` crate, version 1.2.3 (2026-11-25), supports TOML 1.1 and works with serde.
- **Codex** already configures MCP servers in TOML, as `[mcp_servers.<name>]` tables with `command` and `args`, or `url`.
- **Claude Desktop** and many other agents configure MCP servers in **JSON**, under an `mcpServers` key. JSON has no comments.
- **YAML**: the most used Rust YAML crate, `serde_yaml`, is marked deprecated (version `0.9.34+deprecated`); only forks continue it. YAML also has well-known traps, such as indentation mistakes and values that change type unexpectedly.

## Decision

**Proposed:** The config file is **TOML**, read with the `toml` crate and serde.

- Unknown keys are an **error**, not ignored, so a typo like `alow` can't silently turn a rule off. This follows "fail closed".
- The whole file is checked at start-up, and Naka refuses to start with a clear message naming the line and key.
- The file never holds secret values, only references to where a secret lives. How references work is [open question 8](../architecture/overview.md#open-questions).
- Each server's table is named by its server ID ([ADR 0006](0006-tool-naming.md)).

An illustration of the shape only. The key names are **not final** and nothing reads this file yet:

```toml
# Illustration only: proposed shape, not a working config.
[servers.files]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/Users/me/projects"]

[servers.jira-cloud]
url = "https://mcp.example.com/mcp"
```

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **TOML (proposed)** | Comments; clear types; familiar from Cargo and Codex; well-supported crate | Deeply nested data gets wordy; less common outside Rust and Python |
| JSON | Matches Claude Desktop's `mcpServers` files; every tool reads it | No comments; easy to break with a trailing comma; poor for a file people review |
| YAML | Very common in DevOps; good for nesting | Main Rust crate deprecated; indentation and type surprises are risky for a security config |
| KDL or JSON5 | Readable; comments | Few people know them; smaller libraries |
| Several formats | Users pick their favourite | Every rule and doc example has to be written and tested more than once |

## Consequences

- People coming from Claude Desktop must rewrite their JSON server list as TOML. An import helper could do this later, but it isn't planned yet.
- A config reference page (`docs/reference/`) will be written once the first keys exist in code, as the [docs conventions](../README.md#conventions) require.
- Strict checking means a newer config can fail on an older Naka. The config may need a version number later; we'll decide that when the format first changes.

## Links

Sources, all checked 2026-12-18:

- `toml` crate (1.2.3, TOML 1.1): https://crates.io/crates/toml
- `serde_yaml` (deprecated): https://crates.io/crates/serde_yaml
- Codex MCP config in TOML: https://learn.chatgpt.com/docs/extend/mcp.md?surface=cli
- Claude Desktop MCP config in JSON (`mcpServers`): https://modelcontextprotocol.io/docs/2026-07-28/develop/connect-local-servers.md

Related: [Architecture overview](../architecture/overview.md), [ADR 0006](0006-tool-naming.md)
