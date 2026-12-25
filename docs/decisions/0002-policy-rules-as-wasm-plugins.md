# 0002. Write policy rules as WebAssembly plugins

- **Status:** Accepted
- **Date:** 2026-12-18
- **Deciders:** Roshan (accepted 2026-12-25; Roshan decides Naka on his own from this date)

## Context

Built-in checks (allow-lists, rate limits) cover common needs, but every team has its own rules: "no deletes outside working hours", "mail only to company addresses", "mask card numbers". We want people to add rules without changing or rebuilding Naka, and in a language they already know.

Rules run inside the gateway, on every call, and may be written by someone else. They must not be able to slow Naka down badly, read its secrets, or reach the network or disk.

## Decision

Custom rules are WebAssembly (WASM) plugins. Naka loads them at start-up and runs them in a sandbox, with no file or network access by default and limits on time and memory. A plugin sees the details of a tool call and answers allow or deny, with a reason. If a plugin fails or runs out of time, the call is denied.

This is the feature that sets Naka apart from a plain proxy.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **WASM plugins** | Any language; strong sandbox; fast; portable | Newer tooling; plugin interface takes design work |
| A rule language (for example, a small expression language or OPA/Rego) | Easy for simple rules; no compiling | One more language to learn; harder for complex logic |
| Rules compiled into Naka (Rust only) | Simplest to build | Every rule needs a rebuild; only Rust |
| Call an external service (webhook) per decision | Any language | Adds network latency and a new point of failure to every call |

## Open questions

Answered on 2026-12-25, when this record was accepted: see [plugin-interface.md](../architecture/plugin-interface.md). In short: Extism on Wasmtime; version 1 plugins only allow, deny or ask; no separate simple rule format yet.


- Which WASM runtime (for example Wasmtime, or a plugin framework built on one such as Extism)?
- The exact interface: what data a plugin receives and what it can return. Can it change inputs or mask results, or only allow and deny?
- Should there also be a simple built-in rule format for common cases, so not every rule needs a plugin?

## Consequences

- We must design and document a stable plugin interface, with a version number, before others write plugins.
- We'll ship a few example plugins and a guide, in Rust and at least one other language.
- Plugin errors and time-outs must be logged clearly, since they deny calls.

## Links

- [Architecture overview](../architecture/overview.md)
- [Security model](../architecture/security-model.md)
- [Roadmap: milestone 3](../roadmap.md#3-sandbox-and-wasm-rule-plugins-weeks-5-6)
