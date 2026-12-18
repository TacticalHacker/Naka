# 0001. Build Naka in Rust

- **Status:** Accepted
- **Date:** 2026-12-18
- **Deciders:** Roshan, Nikhil

## Context

Naka sits in the path of every tool call an agent makes, so it has to be fast, use little memory, and be easy to install. It handles secrets and untrusted input, so memory-safety bugs would be serious. It also has to run WebAssembly plugins.

Naka is also a learning project: Roshan (Node.js and TypeScript) and Nikhil (Java and Spring) set out to build something real in Rust together.

## Decision

Write Naka in Rust and ship it as a single binary.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Rust** | One small binary, low latency, memory safety, strong WASM runtimes, the language we want to learn | Slower to write while we learn it |
| TypeScript (Node.js) | Roshan knows it well; the official MCP SDK is TypeScript | Needs a runtime installed; heavier; weaker sandboxing for plugins |
| Java (Spring) | Nikhil knows it well; mature ecosystem | Needs a JVM; slower start; heavier for a "drop-in" binary |
| Go | Single binary, simple concurrency | Neither of us is aiming to learn it; WASM hosting less mature than Rust |

## Consequences

- Easy distribution: one binary per platform, no runtime to install.
- Both of us are learning Rust, so early code will need extra review and refactoring. Keep modules small and well commented.
- We'll lean on established crates (for async, HTTP and WASM) rather than writing our own.

## Links

- [Vision](../vision.md)
- [ADR 0002: WASM plugins](0002-policy-rules-as-wasm-plugins.md)
