# 0005. Use Tokio, axum and reqwest

- **Status:** Proposed
- **Date:** 2026-12-18
- **Deciders:** Roshan, Nikhil (to agree)

## Context

Naka waits on many things at once: agent connections, upstream servers, child processes, timers for rate limits, and writes to the audit log. In Rust this means picking an **async runtime** (the engine that runs many tasks at once) and an **HTTP stack** (a server for agents, a client for remote MCP servers, and later the replay page).

What we found (checked 2026-12-18):

- The MCP SDK we propose in [ADR 0004](0004-use-official-rust-mcp-sdk.md), rmcp, **requires Tokio**. Its HTTP server is a Tower service built on hyper, and its own examples mount it in **axum** 0.8. Its default HTTP client is **reqwest**.
- **Tokio** 1.54.2 (2026-12-11) is the most used async runtime in Rust.
- **axum** 0.8.9 is the web framework from the Tokio project, built on hyper and Tower.
- **hyper** 1.13.1 (2026-12-07) is the low-level HTTP library under both axum and reqwest.
- **reqwest** 0.13.5 (2026-09-08) is the common HTTP client.
- **async-std** has been discontinued; its own README says to use smol instead. **smol** is small and well liked, but its last release, 2.0.2, was in 2024-09, and most libraries we need don't run on it.

## Decision

**Proposed:**

- **Tokio** as the async runtime, including `tokio::process` for stdio servers and Tokio timers for rate limits.
- **axum** for every HTTP endpoint Naka serves: the MCP endpoint (rmcp's service mounted inside it), a health check, and later the replay page.
- **reqwest** (with rustls, so no OpenSSL to install) for calls to remote MCP servers, through rmcp.
- **tracing** for Naka's own diagnostic logs. This is separate from the audit log, which is a product feature with its own format.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Tokio + axum + reqwest (proposed)** | What rmcp already uses, so nothing to bridge; the most documented stack in Rust; Tower middleware fits checks like timeouts and limits | Large dependency tree; slower first build |
| Tokio + raw hyper | Fewer layers; full control | More code for routing, the health check and the replay page, all of which axum gives us |
| Tokio + actix-web | Fast and mature | Different style from rmcp's Tower-based service; two web models in one binary |
| smol | Small and simple | rmcp doesn't run on it; no release since 2024-09 |
| async-std | Familiar API | Discontinued |

## Consequences

- One runtime for everything, so no bridging code between libraries.
- We learn Tokio's model (tasks, channels, `select!`) early; there's plenty of material, including the official Tokio tutorial.
- Blocking work (for example, writing the audit log file) runs on Tokio's blocking pool or a dedicated writer task, so a slow disk never holds up tool calls.
- The WASM plugin runtime ([ADR 0002](0002-policy-rules-as-wasm-plugins.md), milestone 3) must work alongside Tokio. We'll check that when we pick it.
- Building release binaries with rustls avoids system OpenSSL on Linux, macOS and Windows.

## Links

Sources, all checked 2026-12-18:

- rmcp dependencies (Tokio required; hyper and reqwest optional): https://crates.io/crates/rmcp/3.16.0/dependencies
- rmcp examples using axum 0.8: https://github.com/modelcontextprotocol/rust-sdk (`examples/servers/Cargo.toml`)
- Tokio: https://docs.rs/crate/tokio/latest
- axum: https://docs.rs/crate/axum/latest
- hyper: https://crates.io/crates/hyper
- reqwest: https://crates.io/crates/reqwest
- async-std discontinued notice: https://cdn.jsdelivr.net/gh/async-rs/async-std@main/README.md
- smol: https://crates.io/crates/smol

Related: [ADR 0004](0004-use-official-rust-mcp-sdk.md), [ADR 0002](0002-policy-rules-as-wasm-plugins.md)
