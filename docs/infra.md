# Shipping and running Naka

> Status: Draft · Last updated: 2026-12-25

How Naka gets from this repo to the people who use it, and where it runs. One part is decided: Naka is **self-hosted** ([ADR 0008](decisions/0008-self-hosted-only.md)). Everything else on this page is **Proposed**, and nothing below exists yet unless it says so.

## What people install

One small program, `naka`, plus a config file they write, `naka.toml`. No Rust, database or extra service is needed to run it. People use it the way the [quick start](../README.md#quick-start) does today: write `naka.toml`, then point Claude, Cursor or any MCP client at Naka instead of at their servers.

## How they'll get it

| Way | Command | For |
| --- | --- | --- |
| GitHub Releases | Download, or a one-line install script (`curl ... \| sh`) | Everyone. Ready-made programs for macOS, Linux and Windows. |
| Homebrew | `brew install tacticalhacker/tap/naka` | Mac users. Needs a `homebrew-tap` repo under Tactical Hacker. |
| crates.io | `cargo install naka` | People who already have Rust. crates.io is Rust's npm registry. |
| Docker image | `docker run ...` | Later: teams that run one shared Naka over HTTP. |

The first three can come from one tool, **cargo-dist**: it builds the programs for each system when we push a version tag such as `v0.1.0`, attaches them to a GitHub Release, and writes the install script and the Homebrew formula. [ADR 0010](decisions/0010-releases-with-dist.md) picks dist.

## Before the first release

- [x] **Licence.** MIT OR Apache-2.0, the usual choice for Rust projects ([LICENSE-MIT](../LICENSE-MIT), [LICENSE-APACHE](../LICENSE-APACHE)).
- [x] **CI.** Every pull request is built, tested, linted and format-checked, so releases come from tested code. This exists: [.github/workflows/ci.yml](../.github/workflows/ci.yml).
- [x] **Milestone 1 finished.** Several servers behind one Naka, over stdio or HTTP.
- [x] **Release setup.** dist is configured ([dist-workspace.toml](../dist-workspace.toml), [.github/workflows/release.yml](../.github/workflows/release.yml)), as [ADR 0010](decisions/0010-releases-with-dist.md) decided. Nothing has been published yet.
- [x] **SECURITY.md**, saying how to report a problem privately ([SECURITY.md](../SECURITY.md)).
- [ ] **Launch.** A five-minute quick start tested by someone new, a launch post and the Tactical Hacker video (milestone 4 in the [roadmap](roadmap.md)).

## How to release (for the maintainers)

Nothing is published until a maintainer pushes a version tag. The steps:

1. Check that `main` is green, and that `version` in `crates/naka/Cargo.toml` and `crates/naka-core/Cargo.toml` is the version you want (both `0.1.0` today).
2. See what would be built, without building it: `cargo install cargo-dist --locked`, then `dist plan`. It lists the five downloads (macOS on Apple and Intel chips, Linux on x86-64 and ARM, Windows) and the two install scripts.
3. Tag and push:
   ```bash
   git tag v0.1.0
   git push origin v0.1.0
   ```
   The **Release** workflow builds every target, makes a GitHub Release with the files, checksums and install scripts, and publishes it. On pull requests it only runs `dist plan`, so a broken release setup shows up before the tag.
4. People then install with the script on the release page (`curl ... | sh` on macOS and Linux, a PowerShell line on Windows).
5. **crates.io, by hand**, once you have an API token from crates.io (`cargo login`): `cargo publish -p naka-core`, then `cargo publish -p naka`. The names `naka` and `naka-core` were free on 2026-12-25.
6. **Homebrew, later.** Create a `homebrew-tap` repo under TacticalHacker, add `"homebrew"` to `installers` and `tap = "TacticalHacker/homebrew-tap"` plus `publish-jobs = ["homebrew"]` in `dist-workspace.toml`, run `dist generate`, and add a `HOMEBREW_TAP_TOKEN` secret that can push to the tap.

The release builds use the `dist` profile (release mode with thin link-time optimisation), set in the workspace `Cargo.toml`.

## Where Naka runs

| Setup | How the agent reaches Naka | Works today? |
| --- | --- | --- |
| On your own computer, next to Claude Code, Cursor or another local app | The app starts Naka as a local program (stdio) | Yes, in front of several servers |
| On your own computer, shared by several local apps | `naka serve`: Naka listens on `127.0.0.1` over HTTP, a key per agent ([ADR 0003](decisions/0003-mcp-transports.md)) | Yes |
| On a server your team runs | `naka serve` at an address your team controls, behind HTTPS | Yes, with your own HTTPS proxy in front |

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
