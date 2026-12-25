# Roadmap

> Status: Draft · Last updated: 2026-12-25

The first version was planned over about eight weeks, in four milestones. With approvals and the sandbox added ([ADR 0009](decisions/0009-scope-and-sandbox.md)), it will likely take longer. Each milestone should end with something that runs and can be shown.

The milestones and their goals come from the original plan. The task lists and "done when" checks under each one are **proposed** and will change as we learn.

## Where we are

| Milestone | Weeks | State |
| --- | --- | --- |
| 0. Docs and design | Now | Done |
| 1. Proxy and logging | 1-2 | Done: several servers, over stdio or HTTP |
| 2. Allow-lists, approvals and secrets | 3-4 | Done |
| 3. Sandbox and WASM rule plugins | 5-6 | Mostly done: Docker and gVisor, WASM plugins with one example; more examples and a plugin guide left |
| 4. Replay page and launch | 7-8 | Started: local replay page and release setup; quick-start test, launch post and video left |

How Naka will be shipped, and why it's self-hosted, is in [infra.md](infra.md).

**Order of work** ([ADR 0009](decisions/0009-scope-and-sandbox.md)): several servers behind one Naka (done), then approvals (done), then the sandbox (Docker started), then WASM rule plugins.

Update this table whenever a milestone starts or finishes.

---

## 0. Docs and design

**Goal:** agree on what we're building before writing code.

- [x] README, vision, roadmap and docs layout
- [x] Agree the first decision records. [Rust](decisions/0001-build-in-rust.md) is accepted; [WASM plugins](decisions/0002-policy-rules-as-wasm-plugins.md), scope and sandbox (0009), releases (0010) and raw JSON (0011) were accepted by Roshan on 2026-12-25.
- [x] Decide who runs Naka: self-hosted only ([ADR 0008](decisions/0008-self-hosted-only.md))
- [x] Answer the open questions in [architecture/overview.md](architecture/overview.md#open-questions) that block milestone 1
- [x] Choose a licence: MIT OR Apache-2.0 ([LICENSE-MIT](../LICENSE-MIT), [LICENSE-APACHE](../LICENSE-APACHE))

## 1. Proxy and logging (weeks 1-2)

**Goal:** a proxy that forwards MCP calls to several servers and logs each one.

Proposed tasks:

- [x] Cargo workspace, CI (build, test, lint, format). CI runs on every pull request ([.github/workflows/ci.yml](../.github/workflows/ci.yml)).
- [x] Build and run natively on Windows as well as macOS and Linux (see [contributing.md](contributing.md#windows)). CI checks Linux only.
- [x] Accept connections from an MCP client, over stdio (`naka naka.toml`) or Streamable HTTP (`naka serve naka.toml`)
- [x] Connect to several upstream MCP servers from a config file (`[servers.<id>]` in `naka.toml`)
- [x] Merge their tool lists into one, with names that can't clash (`<server ID>__<tool>`, [ADR 0006](decisions/0006-tool-naming.md))
- [x] Forward each tool call to the right server and return the result
- [x] One error type (`NakaError`, built with thiserror), and end-to-end tests that run the real program against a fake MCP server
- [x] Naka's own settings in a `[naka]` table: agent name, log file, approval time limit
- [x] Write one log entry per call: time, agent, server, tool, inputs, result, duration. Every message is logged as a JSON line with its time, server and tool (and, over HTTP, its agent); `naka replay` pairs calls with results and shows the duration.

**Done when:** Claude can use tools from two different MCP servers through one Naka address, and every call shows up in the log.

## 2. Allow-lists, approvals and secrets (weeks 3-4)

**Goal:** each agent can only call what it's allowed, a person can approve risky calls, and agents never see a token.

Proposed tasks:

- [x] **Approvals:** a `needs_approval` call waits for a person to say yes or no, instead of being refused. Naka asks in the agent's app (MCP elicitation, which Claude Code shows as a question), as Roshan chose on Dec 23; the replay page shows the decision. Answering from elsewhere (Slack, the replay page) may come later.
- [x] Agent identity: a key per agent over HTTP (`key_env`)
- [x] Per-agent allow-list of servers and tools, deny by default (`[[agents]]` in `naka.toml`), naming tools as `<server ID>/<tool>`; tools the agent can't use are hidden from its tool list. Over HTTP, each agent gets its own.
- [x] Path rules: limit file tools to folders and refuse names like `.env` (done early; see the [config reference](reference/config.md))
- [x] Secrets stored by Naka and added to upstream requests (`[secrets]`, and `env` per server, masked in the log)
- [x] Per-agent, per-tool rate limits (`[[agents.rate_limits]]`)
- [x] Denied calls are logged with the reason, and with the part of `naka.toml` that decided

**Done when:** two agents with different allow-lists see different tools, a blocked call is refused with a clear reason, a held call goes through once a person approves it, and no token appears in any agent's config or prompt.

## 3. Sandbox and WASM rule plugins (weeks 5-6)

**Goal:** a server can be run inside a box that limits what it can touch, and anyone can add their own rules, in any language that compiles to WebAssembly.

Proposed tasks, sandbox first ([ADR 0009](decisions/0009-scope-and-sandbox.md)):

- [x] Optional `sandbox` line per server in `naka.toml`, with the folders and network it may use. Naka writes the container command.
- [x] Docker first, then gVisor (`sandbox = "gvisor"`, Linux only)
- [x] A start-up warning for every server without a sandbox
- [ ] The log and replay page show which box each call ran in, so cards can say "blocked by rule" or "blocked by box". The replay page shows each server's box, and a server error from a boxed server says the box may be the cause. Telling a box block apart from other server errors for sure is still open.

Then the plugins ([ADR 0002](decisions/0002-policy-rules-as-wasm-plugins.md)):

- [x] Define the plugin interface: what a rule sees and what it can answer. The design is in [plugin-interface.md](architecture/plugin-interface.md).
- [x] Run plugins in a sandbox with time and memory limits (Extism, `[[plugins]]` in `naka.toml`)
- [ ] Example rules: "no deletes outside 9 AM to 6 PM", "mail only to company addresses", "mask card numbers". "Mail only to company addresses" exists: `plugins/company-mail`.
- [ ] Guide to writing a plugin, in Rust and one other language

**Done when:** the "mail only to company addresses" rule blocks the prompt-injection demo (use case 6 in [vision.md](vision.md#use-cases)).

## 4. Replay page and launch (weeks 7-8)

**Goal:** show what an agent did, and tell people about it.

Proposed tasks:

- [ ] Web page that lists sessions and replays each call in order. An early local version exists: `naka replay` shows each call, who decided, why and which rule (see [contributing.md](contributing.md#see-the-replay-page)).
- [ ] Five-minute quick-start guide, tested by someone who hasn't seen the project
- [x] Release binaries for macOS, Linux and Windows, plus crates.io: set up with dist ([ADR 0010](decisions/0010-releases-with-dist.md)); a maintainer publishes by pushing a version tag ([infra.md](infra.md#how-to-release-for-the-maintainers)). Homebrew needs a tap repo first.
- [ ] Launch post
- [ ] Tactical Hacker demo video showing use cases 2 and 6

**Done when:** a stranger can go from the README to a working setup in five minutes, and the video is published.

---

## Later ideas

Not planned yet. Each needs a decision before it moves up.

- Approve held calls from Slack or a phone, not only on your own computer
- Sign-in through an identity provider (SSO) for agents and people
- Export the audit log to other tools (for example, OpenTelemetry or a SIEM)
- Hiding sensitive data in results before they reach the model
- A hosted demo (a demo only: Naka itself stays self-hosted, [ADR 0008](decisions/0008-self-hosted-only.md))
- Naka over HTTP at an internet address, with sign-in, so cloud AI apps (Claude on a phone or the web, Copilot on github.com) can use it. See [infra.md](infra.md#where-naka-runs)
