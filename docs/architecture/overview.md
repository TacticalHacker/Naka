# Architecture overview

> Status: Draft · Last updated: 2026-12-25

**Most of this page is built.** What the code does today, in detail, is in the [security model](security-model.md#what-the-code-does-today). This page describes the shape of Naka and where each part lives in the code. Settled choices are recorded in [decisions/](../decisions/README.md).

## How it works today

For a diagram you can step through, open [architecture.html](../architecture.html) in a browser.

The early proxy already shows the core idea:

```
                                       ┌-- stdio -->  MCP server "files"
Claude Code  <-- stdio -->  Naka  <----┤
                                       └-- stdio -->  MCP server "memory"
```

1. You tell Claude Code to start Naka instead of the real servers (`claude mcp add naka -- naka naka.toml`).
2. Naka reads `naka.toml`, then starts every server listed there itself, as its own child programs, and asks each for its tools.
3. Naka answers Claude's start-up handshake and tool list itself: one list with every server's tools, each named `<server ID>__<tool>`.
4. Every tool call from Claude passes through Naka. It is checked against the rules; Naka forwards the allowed ones to the server that owns the tool and answers the rest itself, so no server sees them.
5. Every message is written to the log, and `naka replay` shows it as a page.

Claude doesn't know Naka's rules: it just can't reach the server except through Naka. Its own built-in tools (reading files, running a shell) don't go through Naka at all, which is why Naka protects most when it is an agent's only way to its tools. Naka never sees the conversation or the prompts, only tool calls and their results.

## The big picture

Naka is a single binary. To agents, it looks like one MCP server. To the real MCP servers, it looks like one MCP client.

```
  Agents (Claude, Cursor, custom)
            │  MCP
            ▼
  ┌─────────────────── Naka ───────────────────┐
  │  Listener      accepts agent connections   │
  │     ▼                                      │
  │  Identity      which agent is this?        │
  │     ▼                                      │
  │  Policy        allow-list, rate limit,     │──▶ Audit log ──▶ Replay page
  │     │          WASM rule plugins           │    (every call and decision)
  │     ▼                                      │
  │  Secrets       add credentials             │
  │     ▼                                      │
  │  Router        pick the upstream server    │
  └────────────────────────────────────────────┘
            │  MCP
            ▼
  MCP servers (GitHub, Jira, database, ...)
```

## Components

| Component | Job | Milestone |
| --- | --- | --- |
| **Listener** | Accepts MCP connections from agents: stdio (`proxy.rs`) or HTTP (`http.rs`) | 1 |
| **Router** | Knows which upstream server owns which tool; merges tool lists; forwards calls | 1 |
| **Upstream connections** | Keeps connections to the real MCP servers | 1 |
| **Audit log** | Records every call, decision and result, in order | 1 |
| **Identity** | Works out which agent is calling: `[naka] agent` over stdio, the agent's key over HTTP | 2 |
| **Policy engine** | Applies allow-lists and path rules (`policy.rs`, `paths.rs`), then plugins (`plugins.rs`) and rate limits (`limits.rs`); returns allow, deny or hold with a reason | 2, 3 |
| **Secrets** | Reads credentials from the environment and hands each server its own; masks them in the log (`secrets.rs`) | 2 |
| **Plugin host** | Runs WASM rule plugins in Extism with time and memory limits (`plugins.rs`) | 3 |
| **Replay page** | Web page that reads the audit log and steps through a session | 4 |
| **Config** | One file describing agents, servers, secrets references and rules | 1 onwards |

## Life of a tool call

1. An agent connects to Naka and asks for the list of tools.
2. Naka works out who the agent is, and returns only the tools that agent is allowed to see.
3. The agent calls a tool.
4. The **policy engine** checks, in order: is the tool on this agent's allow-list, is the agent within its rate limit, and do the rule plugins allow it. The first "deny" wins.
5. If allowed, Naka adds the right **secrets** and forwards the call to the upstream server.
6. The result comes back. Plugins may inspect or mask it before it reaches the agent (later milestone).
7. The **audit log** records the call, every decision and the result, whether it was allowed or not.

## Design principles

- **Deny by default.** An agent sees and calls nothing unless allowed.
- **Fail closed.** If a rule can't be checked (plugin crashes, times out), the call is denied.
- **Agents never hold secrets.** Credentials are only ever in Naka and in upstream requests.
- **Log everything, including denials.** A refused call is as important to record as an allowed one.
- **One binary, one config file.** No database or extra service needed to get started.

## Open questions

These need answers, ideally as decision records. Those marked *blocks M1* should be settled before milestone 1 starts.

| # | Question | Notes |
| --- | --- | --- |
| 1 | Which MCP transports do we support first? *(blocks M1)* | Decided in [ADR 0003](../decisions/0003-mcp-transports.md): stdio and Streamable HTTP on both sides, protocol 2026-07-28 with 2025-11-25 fallback. |
| 2 | Use an existing Rust MCP library, or write our own protocol layer? *(blocks M1)* | Decided in [ADR 0004](../decisions/0004-use-official-rust-mcp-sdk.md): the official SDK, rmcp, after a short spike. Superseded by [ADR 0011](../decisions/0011-forward-raw-json-without-rmcp.md): raw JSON over stdio, rmcp maybe for HTTP later. |
| 3 | Which async runtime and HTTP stack? *(blocks M1)* | Decided in [ADR 0005](../decisions/0005-async-runtime-and-http-stack.md): Tokio, axum and reqwest. |
| 4 | How do we name merged tools so two servers can't clash? *(blocks M1)* | Decided in [ADR 0006](../decisions/0006-tool-naming.md): always `server__tool`; refuse to start on a clash. |
| 5 | Config file format? *(blocks M1)* | Decided in [ADR 0007](../decisions/0007-config-format.md): TOML, unknown keys are an error. |
| 6 | Where is the audit log stored? | A file (for example JSON Lines) first, maybe SQLite later. |
| 7 | How do agents identify themselves? | A key per agent, in a header or connection setting. |
| 8 | Where do secrets come from? | Environment variables first; files or a secret manager later. |
| 9 | Which WASM runtime and plugin interface? | See [ADR 0002](../decisions/0002-policy-rules-as-wasm-plugins.md); Extism, with the interface in [plugin-interface.md](plugin-interface.md). |
| 10 | How are MCP features beyond tools handled (resources, prompts, sampling)? | Pass through, block, or apply rules? |
