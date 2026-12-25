# 0011. Forward MCP messages as raw JSON, without rmcp, for now

- **Status:** Accepted
- **Date:** 2026-12-25
- **Deciders:** Roshan (accepted 2026-12-25; Roshan decides Naka on his own from this date)

## Context

[ADR 0004](0004-use-official-rust-mcp-sdk.md) (Accepted) chose the official Rust SDK, rmcp, for the protocol and both transports, after a short spike. The spike was never run. The code that grew from Roshan's first experiment (PR 6 onwards) speaks MCP itself instead: it reads each line from stdin as JSON with `serde_json`, looks only at the fields it needs (`method`, `id`, `params.name`, `params.arguments`), and forwards everything else untouched.

So the code and an accepted decision disagree. Our rules say the code wins as the source of truth, and that we don't quietly work around an accepted record. This record proposes making the code's approach official, for stdio, and says when we'd move to rmcp.

What the raw-JSON approach has shown so far:

- Fields Naka doesn't know (new spec fields, `_meta`) survive the trip, because Naka never rebuilds a message. That was ADR 0004's main worry about rmcp.
- The parts Naka needs from MCP over stdio are small: the handshake, `tools/list` with paging, `tools/call`, notifications, `elicitation/create` for approvals, and `notifications/cancelled`. About 2,400 lines across five files, tests included (`gate`, `gateway`, `proxy`, `upstream`, `router`).
- Every message is plain JSON, which suits a learning project: Roshan and Nikhil can see the protocol, not an SDK's types.

## Decision

Keep forwarding MCP messages as raw JSON over stdio, with our own small reader in `naka-core`. Revisit when we add Streamable HTTP ([ADR 0003](0003-mcp-transports.md)): HTTP sessions, auth and resumable streams are where rmcp would save the most work. At that point, try rmcp for the HTTP transport only, keeping message bodies as raw JSON, which is the fallback ADR 0004 already describes.

ADR 0004's status is now `Superseded by 0011`; its text stays as it is.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Raw JSON now, rmcp maybe for HTTP later (proposed)** | Matches the working code; unknown fields can't be lost; easy to read and learn from | We follow spec changes ourselves; we haven't run the official conformance tests |
| Move to rmcp now, as ADR 0004 says | Tracks the spec; conformance tested | Rewrites working, tested code; the unknown-fields check is still not done |
| rmcp for transports only, raw JSON bodies, now | Uses the SDK where it helps | Over stdio, the transport is a line reader: little to gain today |

## Consequences

- We must watch MCP spec changes ourselves, at least for the methods listed above.
- We should run the official MCP conformance tests against Naka before the first release, if they can run against a proxy.
- The overview and ADR 0005 mention rmcp in places; they stay as written until this is decided.

## Links

- [ADR 0004: use rmcp](0004-use-official-rust-mcp-sdk.md)
- [ADR 0003: transports](0003-mcp-transports.md)
- The reader: `crates/naka-core/src/gate.rs`
