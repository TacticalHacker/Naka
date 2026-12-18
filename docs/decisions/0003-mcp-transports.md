# 0003. Which MCP transports Naka supports first

- **Status:** Proposed
- **Date:** 2026-12-18
- **Deciders:** Roshan, Nikhil (to agree)

## Context

A transport is how MCP messages travel between two programs. Naka has two sides, and each side needs its own choice:

- **Agent side (downstream):** how Claude, Cursor or a custom agent talks to Naka.
- **Server side (upstream):** how Naka talks to the real MCP servers.

What the MCP spec says today (checked 2026-12-18):

- The current spec version is **2026-07-28**. It defines two standard transports: **stdio** (the client starts the server as a child process and they exchange one JSON message per line) and **Streamable HTTP** (each message is an HTTP POST to one endpoint; the reply is plain JSON or a short event stream).
- The older **HTTP+SSE** transport (from 2024-11-05) is now formally *Deprecated*. New implementations should not adopt it.
- 2026-07-28 made MCP **stateless**: no `initialize` handshake, no `Mcp-Session-Id`. Every request carries its own protocol version and capabilities.
- Streamable HTTP requests now carry `Mcp-Method` and `Mcp-Name` headers, so a gateway can see which tool is being called without reading the body. Anything that does read the body **must** check the headers match it.
- Many clients and servers still speak **2025-11-25**, which used sessions and a handshake. The spec describes how to detect and fall back to that older style.

Popular agents support both stdio and Streamable HTTP. For example, Codex configures a local server with `command` and a remote one with `url`.

## Decision

**Proposed:** In milestone 1, support **stdio and Streamable HTTP on both sides**, speaking protocol **2026-07-28**, with fallback to **2025-11-25** for older peers. Do not support the deprecated HTTP+SSE transport.

- **Agent side:** Streamable HTTP is the main mode: one Naka process on `127.0.0.1`, shared by every agent. A stdio mode exists for agents that can only start local servers.
- **Server side:** Naka starts stdio servers as child processes, and connects to remote ones over Streamable HTTP.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Both transports, both sides (proposed)** | Works with every popular agent and server on day one; the SDK in [ADR 0004](0004-use-official-rust-mcp-sdk.md) already has all four pieces | More combinations to test |
| Streamable HTTP only | One code path; one shared process makes rate limits and the log simple | Most local MCP servers (GitHub, filesystem, many `npx` ones) are stdio only; some agents only launch stdio servers |
| stdio only | Simplest; how most people start with MCP | Each agent starts its own Naka, so rate limits and the log are split across processes; no remote servers |
| Also support HTTP+SSE | Reaches very old servers | Deprecated by the spec; extra code for a shrinking set of servers |
| 2026-07-28 only, no fallback | Less code | Many servers and clients still speak 2025-11-25; they would fail to connect |

## Consequences

- In stdio mode, each agent starts its own copy of Naka. Rate limits and the audit log must work when several copies share one config and one log file, or the docs must say that HTTP mode is the one to use for shared limits.
- Agent identity ([open question 7](../architecture/overview.md#open-questions), milestone 2) works differently per transport: a header on HTTP, a start-up setting in stdio mode.
- When the HTTP listener reads a request body, it must reject requests whose `Mcp-Method` or `Mcp-Name` header doesn't match the body, as the spec requires. When Naka renames a tool ([ADR 0006](0006-tool-naming.md)), it must rewrite both the body and the headers before forwarding.
- The HTTP listener binds to `127.0.0.1` by default and checks the `Origin` header, as the spec requires, to block DNS-rebinding attacks.
- Supporting two protocol versions means testing against both. The SDK's conformance suites cover both versions (see ADR 0004).

## Links

Sources, all checked 2026-12-18:

- MCP spec 2026-07-28, transports: https://modelcontextprotocol.io/specification/latest/basic/transports
- Streamable HTTP (headers, validation, backward compatibility): https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http.md
- stdio (framing, shutdown, detecting older servers): https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio.md
- Changelog for 2026-07-28 (stateless, HTTP+SSE deprecated): https://modelcontextprotocol.io/specification/2026-07-28/changelog.md
- Release announcement (final spec published 2026-07-28): https://blog.modelcontextprotocol.io/posts/2026-07-28-release-candidate/
- Codex MCP config (stdio `command`, Streamable HTTP `url`): https://learn.chatgpt.com/docs/extend/mcp.md?surface=cli

Related: [Architecture overview](../architecture/overview.md), [ADR 0004](0004-use-official-rust-mcp-sdk.md), [ADR 0006](0006-tool-naming.md)
