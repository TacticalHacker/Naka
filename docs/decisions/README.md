# Decision records

Each big technical choice gets one short file here, called a decision record (often "ADR", architecture decision record). It says what we decided, why, and what else we considered. Months from now, this is how anyone (or any AI agent) can tell *why* Naka is the way it is.

## Index

| # | Decision | Status | Date |
| --- | --- | --- | --- |
| [0001](0001-build-in-rust.md) | Build Naka in Rust | Accepted | 2026-12-18 |
| [0002](0002-policy-rules-as-wasm-plugins.md) | Write policy rules as WebAssembly plugins | Accepted | 2026-12-18 |
| [0003](0003-mcp-transports.md) | Support stdio and Streamable HTTP on both sides | Accepted | 2026-12-19 |
| [0004](0004-use-official-rust-mcp-sdk.md) | Use the official Rust MCP SDK (rmcp) | Superseded by 0011 | 2026-12-19 |
| [0005](0005-async-runtime-and-http-stack.md) | Use Tokio, axum and reqwest | Accepted | 2026-12-19 |
| [0006](0006-tool-naming.md) | Name merged tools as `server__tool` | Accepted | 2026-12-19 |
| [0007](0007-config-format.md) | Write the config file in TOML | Accepted | 2026-12-19 |
| [0008](0008-self-hosted-only.md) | Naka is self-hosted only, for now | Accepted | 2026-12-19 |
| [0009](0009-scope-and-sandbox.md) | What Naka is, an optional sandbox per server, and what to build next | Accepted | 2026-12-21 |
| [0010](0010-releases-with-dist.md) | Ship releases with dist (formerly cargo-dist) | Accepted | 2026-12-25 |
| [0011](0011-forward-raw-json-without-rmcp.md) | Forward MCP messages as raw JSON, without rmcp, for now | Accepted | 2026-12-25 |

## How to add one

1. Copy [0000-template.md](0000-template.md) to the next number, for example `0003-config-format.md`.
2. Fill it in. Keep it to one page.
3. Add it to the index above.
4. Open a pull request. Both maintainers review it.
5. Once agreed, set the status to `Accepted` and merge.

## Rules

- **Write one when** the choice is hard to undo, affects more than one part of the code, or someone will ask "why did we do it this way?"
- **Never rewrite an accepted record.** If we change our mind, write a new record and set the old one to `Superseded by 00NN`.
- **Statuses:** `Proposed`, `Accepted`, `Rejected`, `Superseded by 00NN`.
- **Numbers are never reused**, even for rejected records.
