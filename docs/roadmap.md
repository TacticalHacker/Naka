# Roadmap

> Status: Draft · Last updated: 2026-12-22

The first version is planned over about eight weeks, in four milestones. Each milestone should end with something that runs and can be shown.

The milestones and their goals come from the original plan. The task lists and "done when" checks under each one are **proposed** and will change as we learn.

## Where we are

| Milestone | Weeks | State |
| --- | --- | --- |
| 0. Docs and design | Now | Mostly done: ADR 0002 still open |
| 1. Proxy and logging | 1-2 | In progress: works in front of one server |
| 2. Allow-lists and secrets | 3-4 | Started early: allow-list and path rules for one agent |
| 3. WASM rule plugins | 5-6 | Not started |
| 4. Replay page and launch | 7-8 | Started early: local replay page |

How Naka will be shipped, and why it's self-hosted, is in [infra.md](infra.md).

Update this table whenever a milestone starts or finishes.

---

## 0. Docs and design

**Goal:** agree on what we're building before writing code.

- [x] README, vision, roadmap and docs layout
- [ ] Agree the first decision records. [Rust](decisions/0001-build-in-rust.md) is accepted; [WASM plugins](decisions/0002-policy-rules-as-wasm-plugins.md) is still proposed, to agree with Nikhil.
- [x] Decide who runs Naka: self-hosted only ([ADR 0008](decisions/0008-self-hosted-only.md))
- [x] Answer the open questions in [architecture/overview.md](architecture/overview.md#open-questions) that block milestone 1
- [x] Choose a licence: MIT OR Apache-2.0 ([LICENSE-MIT](../LICENSE-MIT), [LICENSE-APACHE](../LICENSE-APACHE))

## 1. Proxy and logging (weeks 1-2)

**Goal:** a proxy that forwards MCP calls to several servers and logs each one.

Proposed tasks:

- [x] Cargo workspace, CI (build, test, lint, format). CI runs on every pull request ([.github/workflows/ci.yml](../.github/workflows/ci.yml)).
- [ ] Accept connections from an MCP client. Works over stdio, in front of one server; Streamable HTTP later.
- [ ] Connect to several upstream MCP servers from a config file
- [ ] Merge their tool lists into one, with names that can't clash
- [ ] Forward each tool call to the right server and return the result
- [ ] Write one log entry per call: time, agent, server, tool, inputs, result, duration. Every message is logged as a JSON line with its time; `naka replay` pairs calls with results and shows the duration. Agent and server IDs come with identities and several servers.

**Done when:** Claude can use tools from two different MCP servers through one Naka address, and every call shows up in the log.

## 2. Allow-lists and secrets (weeks 3-4)

**Goal:** each agent can only call what it's allowed, and never sees a token.

Proposed tasks:

- [ ] Agent identity (for example, a key per agent)
- [ ] Per-agent allow-list of servers and tools, deny by default. Works for tools, for one agent (`[[agents]]` in `naka.toml`); servers come with milestone 1.
- [x] Path rules: limit file tools to folders and refuse names like `.env` (done early; see the [config reference](reference/config.md))
- [ ] Secrets stored by Naka and added to upstream requests
- [ ] Per-agent, per-tool rate limits
- [x] Denied calls are logged with the reason, and with the part of `naka.toml` that decided

**Done when:** two agents with different allow-lists see different tools, a blocked call is refused with a clear reason, and no token appears in any agent's config or prompt.

## 3. WASM rule plugins (weeks 5-6)

**Goal:** anyone can add their own rules, in any language that compiles to WebAssembly.

Proposed tasks:

- [ ] Define the plugin interface: what a rule sees and what it can answer
- [ ] Run plugins in a sandbox with time and memory limits
- [ ] Example rules: "no deletes outside 9 AM to 6 PM", "mail only to company addresses", "mask card numbers"
- [ ] Guide to writing a plugin, in Rust and one other language

**Done when:** the "mail only to company addresses" rule blocks the prompt-injection demo (use case 6 in [vision.md](vision.md#use-cases)).

## 4. Replay page and launch (weeks 7-8)

**Goal:** show what an agent did, and tell people about it.

Proposed tasks:

- [ ] Web page that lists sessions and replays each call in order. An early local version exists: `naka replay` shows each call, who decided, why and which rule (see [contributing.md](contributing.md#see-the-replay-page)).
- [ ] Five-minute quick-start guide, tested by someone who hasn't seen the project
- [ ] Release binaries for macOS, Linux and Windows, plus Homebrew and crates.io (plan in [infra.md](infra.md))
- [ ] Launch post
- [ ] Tactical Hacker demo video showing use cases 2 and 6

**Done when:** a stranger can go from the README to a working setup in five minutes, and the video is published.

---

## Later ideas

Not planned yet. Each needs a decision before it moves up.

- Hold risky calls until a human approves them (for example, in Slack)
- Sign-in through an identity provider (SSO) for agents and people
- Export the audit log to other tools (for example, OpenTelemetry or a SIEM)
- Hiding sensitive data in results before they reach the model
- A hosted demo (a demo only: Naka itself stays self-hosted, [ADR 0008](decisions/0008-self-hosted-only.md))
- Naka over HTTP at an internet address, with sign-in, so cloud AI apps (Claude on a phone or the web, Copilot on github.com) can use it. See [infra.md](infra.md#where-naka-runs)
