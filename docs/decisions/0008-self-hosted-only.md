# 0008. Naka is self-hosted only, for now

- **Status:** Accepted
- **Date:** 2026-12-19
- **Deciders:** Roshan

## Context

We had to decide who runs Naka. Naka sees every tool call an agent makes and what comes back, which can include file contents, tickets, mail and query results. Later it will also hold the tokens for every upstream server.

Two ways to offer it:

1. **Self-hosted:** each person or team downloads Naka and runs it on their own laptop, server or cloud account.
2. **Hosted:** we run Naka as a service at an address we own, and people point their agents at it.

## Decision

**Self-hosted only.** Naka is a program people run themselves. Tactical Hacker does not run a hosted Naka for others, for now.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Self-hosted only (chosen)** | Tool calls, results and tokens never leave the user's own machines; nothing for us to run, pay for or secure; fits "one binary, one config file" | Each team sets it up themselves; cloud AI apps need the team to expose Naka over HTTP themselves |
| Hosted by us | Easiest start for users; works with cloud AI apps out of the box | We would hold other people's tokens and data, so we'd need serious security, uptime and support; costs money every month; a bigger promise than two people learning Rust can keep |
| Both | Users choose | Twice the work before the core product is finished |

## Consequences

- Releases must be easy to install and run without Rust: see [docs/infra.md](../infra.md).
- Running Naka where cloud AI apps (Claude on a phone or the web, Copilot on github.com) can reach it is the user's job. It needs Naka over HTTP with sign-in, which is planned but not built.
- The docs must make self-hosting easy: a five-minute quick start, and later a Docker image for teams.
- We can revisit this with a new record if there's real demand for a hosted version once Naka is stable.

## Links

- [docs/infra.md](../infra.md): how Naka will be shipped
- [ADR 0003](0003-mcp-transports.md): transports, including Streamable HTTP on the agent side
- [Security model](../architecture/security-model.md)
