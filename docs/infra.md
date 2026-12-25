# Shipping and running Naka

> Status: Draft · Last updated: 2026-12-25

How Naka gets from this repo to the people who use it, and where it runs. One part is decided: Naka is **self-hosted** ([ADR 0008](decisions/0008-self-hosted-only.md)). Everything else on this page is **Proposed**, and nothing below exists yet unless it says so.

## What people install

One small program, `naka`, plus a config file they write, `naka.toml`. No Rust, database or extra service is needed to run it. People use it the way the [quick start](../README.md#quick-start) does today: write `naka.toml`, then point Claude, Cursor or any MCP client at Naka instead of at their servers.

## How they'll get it (Proposed)

| Way | Command | For |
| --- | --- | --- |
| GitHub Releases | Download, or a one-line install script (`curl ... \| sh`) | Everyone. Ready-made programs for macOS, Linux and Windows. |
| Homebrew | `brew install tacticalhacker/tap/naka` | Mac users. Needs a `homebrew-tap` repo under Tactical Hacker. |
| crates.io | `cargo install naka` | People who already have Rust. crates.io is Rust's npm registry. |
| Docker image | `docker run ...` | Later: teams that run one shared Naka over HTTP. |

The first three can come from one tool, **cargo-dist**: it builds the programs for each system when we push a version tag such as `v0.1.0`, attaches them to a GitHub Release, and writes the install script and the Homebrew formula. Which tool we use is still to be confirmed: [ADR 0010](decisions/0010-releases-with-dist.md) proposes dist, to agree with Nikhil.

## Before the first release

- [x] **Licence.** MIT OR Apache-2.0, the usual choice for Rust projects ([LICENSE-MIT](../LICENSE-MIT), [LICENSE-APACHE](../LICENSE-APACHE)).
- [x] **CI.** Every pull request is built, tested, linted and format-checked, so releases come from tested code. This exists: [.github/workflows/ci.yml](../.github/workflows/ci.yml).
- [ ] **Milestone 1 finished.** Several servers behind one Naka, so it's worth installing.
- [ ] **Launch.** A five-minute quick start tested by someone new, a launch post and the Tactical Hacker video (milestone 4 in the [roadmap](roadmap.md)).

## Where Naka runs

| Setup | How the agent reaches Naka | Works today? |
| --- | --- | --- |
| On your own computer, next to Claude Code, Cursor or another local app | The app starts Naka as a local program (stdio) | Yes, in front of several servers |
| On your own computer, shared by several local apps | Naka listens on `127.0.0.1` over HTTP ([ADR 0003](decisions/0003-mcp-transports.md)) | Not yet (milestone 1) |
| On a server your team runs | Naka over HTTP at an address your team controls | Not yet |

**Cloud AI apps** such as Claude on a phone or the web, or Copilot on github.com, don't run on your computer, so they can't start Naka as a local program. To use Naka they need:

1. Naka over HTTP, at an internet address the app can reach (for example on a small cloud server behind HTTPS).
2. A sign-in step, so only your agents can use it. Cloud apps connect to remote MCP servers through a standard sign-in flow (OAuth), and Naka will need agent keys anyway (milestone 2).

Both are planned for after milestone 1. Because Naka is self-hosted, each team runs that server itself.

## What stays private

- Naka only sees **tool calls and their results**. The conversation with the AI, and the user's prompts, never pass through Naka.
- Tool results can still hold private data: file contents, tickets, mail. The log (`/tmp/naka.log` today, `%TEMP%\naka.log` on Windows) keeps them, so it stays on the machine running Naka. The replay page only listens on `127.0.0.1`.
- Being self-hosted means none of this ever reaches Tactical Hacker.

## Related

- [ADR 0008: self-hosted only](decisions/0008-self-hosted-only.md)
- [Security model](architecture/security-model.md)
- [Roadmap](roadmap.md)
