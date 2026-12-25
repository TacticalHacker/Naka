# 0004. Use the official Rust MCP SDK (rmcp)

- **Status:** Superseded by [0011](0011-forward-raw-json-without-rmcp.md)
- **Date:** 2026-12-19
- **Deciders:** Roshan

## Context

Naka speaks MCP on both sides: as a **server** to agents and as a **client** to real MCP servers ([ADR 0003](0003-mcp-transports.md)). It needs JSON-RPC handling, both transports, two protocol versions, and the new 2026-07-28 features such as routing headers and multi-round-trip requests. We can use a library for this or write our own.

What we found (checked 2026-12-18):

- **rmcp** is the official Rust SDK, from the MCP project itself. The MCP site lists it as **Tier 1**, the highest support level, alongside TypeScript, Python, C#, Go and Ruby.
- Latest version **3.16.0**, released 2026-12-17. Licence Apache-2.0. Needs Rust 1.88 or newer.
- Its README says it implements spec **2026-07-28** and stays compatible with **2025-11-25** and earlier. Its roadmap reports 100% on the official conformance tests for both versions, as server and as client.
- It has everything Naka needs, each behind a Cargo feature: `server`, `client`, `transport-io` (serve over stdio), `transport-child-process` (start a stdio server), `transport-streamable-http-server` and `transport-streamable-http-client-reqwest`.
- It moves fast. Version 1.0 came out 2026-03-03, 2.0 on 2026-06-29 and 3.0 on 2026-07-28, with 16 minor releases since 3.0. It follows semantic versioning and checks for accidental breaking changes on each release.
- Other Rust options exist, but are community projects: `rust-mcp-sdk` (2.1.2) and `tower-mcp` (0.30.4, not yet 1.0).

## Decision

Use **rmcp** for the protocol and both transports. Keep it behind one small module inside Naka, so the rest of the code uses our own types and an SDK upgrade touches one place. Start milestone 1 with a short spike (a day or two) that checks the three things a gateway needs and an ordinary server doesn't:

1. A server built with rmcp can return a tool list assembled at run time, from several upstream servers, and forward each call.
2. Fields Naka doesn't know about (new spec fields, `_meta`, extensions) survive the trip from agent to upstream server and back. A gateway must not silently drop them.
3. Both protocol versions work on both sides.

If the spike fails on point 2, we keep rmcp for transports and connections, but forward message bodies as raw JSON instead of rmcp's typed structs.

**Still open:** the spike has not been run yet. Until it passes, point 2 (unknown fields surviving) is an unchecked risk, not a known fact.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **rmcp, the official SDK (chosen)** | Tier 1; tracks the spec closely; passes the conformance tests; client, server and both transports in one crate; maintained by the MCP project | Three major versions in 2026; its typed structs may drop fields we don't know about (to test in the spike) |
| Our own protocol layer | Full control; can pass any message through untouched | Large and growing spec (two protocol versions, routing headers, multi-round-trip requests, subscriptions, auth); we'd have to pass the conformance tests ourselves; slows milestone 1 a lot |
| `rust-mcp-sdk` (community) | Active; 2.x | Not official; smaller user base; may lag the spec |
| `tower-mcp` (community) | Built on Tower, which fits middleware-style policy checks | Not official; still pre-1.0 |

## Consequences

- We learn one SDK instead of the whole protocol, so milestone 1 can focus on routing and the audit log.
- rmcp requires **Tokio**, which settles most of [ADR 0005](0005-async-runtime-and-http-stack.md).
- We pin rmcp in `Cargo.lock` and upgrade on purpose, reading its release notes. Dependabot or a monthly check keeps us from falling far behind.
- rmcp is Apache-2.0. Our own licence is still undecided; most common open-source licences can use Apache-2.0 dependencies, but we should confirm once we pick one.
- If the SDK lacks something, we contribute upstream rather than fork.

## Links

Sources, all checked 2026-12-18:

- Official SDK list and tiers: https://modelcontextprotocol.io/docs/2026-07-28/sdk.md
- rmcp repository (README, ROADMAP.md, VERSIONING.md): https://github.com/modelcontextprotocol/rust-sdk
- rmcp on docs.rs (feature flags): https://docs.rs/crate/rmcp
- rmcp versions and release dates: https://crates.io/crates/rmcp/versions
- `rust-mcp-sdk`: https://crates.io/crates/rust-mcp-sdk
- `tower-mcp`: https://crates.io/crates/tower-mcp

Related: [ADR 0001](0001-build-in-rust.md), [ADR 0003](0003-mcp-transports.md), [ADR 0005](0005-async-runtime-and-http-stack.md)
