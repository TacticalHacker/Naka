# AGENTS.md

Instructions for AI coding agents working in this repository. Humans should start at [README.md](README.md).

## What this project is

Naka is a gateway written in Rust that sits between AI agents and MCP servers. It gives agents one endpoint for all tools, enforces per-agent allow-lists and rate limits, injects secrets so agents never hold them, runs custom rules as WebAssembly plugins, and records every tool call in an audit log that can be replayed.

**Current state: milestone 1 is in progress.** The code is a working stdio proxy in front of the MCP servers listed in `naka.toml`: it merges their tools into one list, sends each call to the right server, checks each tool call's name against the allow-list in `naka.toml`, and the file paths in its arguments against any path rules, holds `needs_approval` calls until the person allows them in the agent's app, passes secrets to servers without agents seeing them, also serves agents over HTTP with a key each (`naka serve`), applies rate limits, hides tools the agent can't use from its tool list, can run each server in an optional Docker sandbox, refuses anything it can't read, and logs every message as JSON lines to `/tmp/naka.log` (`%TEMP%\naka.log` on Windows) or the `[naka] log_file`, which `naka replay` shows as a local web page. End-to-end tests run the real program against `naka-fake-server`. Rule plugins run as WebAssembly (`[[plugins]]`, Extism). Check [docs/roadmap.md](docs/roadmap.md) for the current milestone before starting work.

## Learning mode

Roshan and Nikhil are building Naka to learn Rust. The goal is that they understand every line, not that the code appears fast. They are experienced engineers (about seven years each, TypeScript/Node and Java/Spring) who have covered the basics, so keep a brisk pace. Unless a human asks otherwise for a specific task:

1. **Structure before code.** Lay out the folders, crates and modules the task needs, and explain why each piece sits where it does.
2. **Teach 2-3 related ideas per step.** Group ideas that belong together (for example enums, `match` and `Result`) instead of one idea at a time.
3. **Compare to TypeScript and Java.** Skip general programming basics. Explain each new Rust idea by how it differs from what they already know, and why Rust does it that way.
4. **Whole functions and files sooner.** Default to complete functions, and whole files when the step needs them, rather than a few lines at a time.
5. **Explain every new Rust idea.** Name it (ownership, borrowing, lifetimes, traits, generics, `Option`/`Result` and `?`, async, and so on) and say what it does in plain words. Don't re-explain ideas they have already practised.
6. **One short hands-on exercise per step.** Each step ends with something they write and run themselves. Only exercise new ideas, not ones already practised.
7. **Hints and review first.** When they are stuck, give a hint before the answer. When they write code, review it and explain your suggestions instead of rewriting it.
8. **Show how to check it.** Say which command to run (`cargo build`, `cargo test`, `cargo clippy`) and what output to expect. When the compiler complains, explain what the error means and why Rust cares.

If a human says "just write it" for a task, write the full code, but still explain the key parts.

Claude Code users get the same approach from the `rust-learning` skill in `.claude/skills/`. If you change these rules, update that skill in the same pull request.

## Repository map

| Path | Contents |
| --- | --- |
| `README.md` | Human-facing overview. A summary, not the source of truth. |
| `LICENSE-MIT`, `LICENSE-APACHE` | Naka is MIT OR Apache-2.0, at the user's option. Set once in the root `Cargo.toml` under `[workspace.package]`. |
| `AGENTS.md` | This file. |
| `CLAUDE.md` | Points Claude Code to this file. |
| `.claude/skills/rust-learning/` | Claude Code skill that applies the Learning mode section above. |
| `.claude/skills/run-replay/` | Claude Code skill that starts, checks, opens and stops the `naka replay` page. Its `scripts/summarise.py` prints what the page shows, without message contents. |
| `.github/workflows/ci.yml` | CI. On every pull request into `main`, and on `main` after each merge, runs `cargo fmt --check`, clippy with `-D warnings`, `cargo build` and `cargo test`, then posts a summary on the run page and as one comment on the PR. Only the comment job can write, and it doesn't run the PR's code. |
| `.github/scripts/ci-summary.sh` | Turns the CI step results and `cargo test` output into that Markdown summary. Can be run locally; see the comment at its top. |
| `Cargo.toml` | Cargo workspace. Every folder in `crates/` is a member. |
| `crates/naka/` | The `naka` program. Only reads the command line and config, then calls `naka-core`. Keep it thin. `tests/end_to_end.rs` runs the real program in front of the fake server. |
| `plugins/company-mail/` | Example rule plugin (Rust, built to WebAssembly). Not part of the workspace. |
| `crates/naka-fake-server/` | A tiny MCP server used only by the end-to-end tests. Not published. |
| `crates/naka-core/` | All the logic, as a library so it can be tested: `config` (reads `naka.toml`), `error` (`NakaError`, the one error type every part's errors fold into), `policy` (allow, deny or hold), `paths` (rules on file paths in a call), `router` (the merged tool list, and which server owns each tool), `sandbox` (the `docker run` command for a boxed server, and the guard that removes its container), `gate` (judges one tool call), `gateway` (what to do with each message, including holding calls for approval, no I/O), `clock` (the `Clock` trait, so tests can control time), `upstream` (starts one server and does the MCP handshake with it, finding `npx.cmd` and the like on Windows), `proxy` (the main loop, for stdio and HTTP sessions), `http` (`naka serve`: HTTP, agent keys and sessions), `limits` (rate limits), `secrets` (`[secrets]` and masking), `plugins` (the WebAssembly rule plugin host), `message_log` (one JSON line per message), `logger` (status lines on stderr, in the shared log format), `replay` (the `naka replay` page, whose HTML is in `assets/replay.html`), plus `audit` and `info`. |
| `naka.example.toml` | Example config. Copy it to `naka.toml`, which git ignores. |
| `SECURITY.md` | How to report a security problem privately. |
| `dist-workspace.toml`, `.github/workflows/release.yml` | Release setup, written by `dist init` (ADR 0010). Regenerate the workflow with `dist generate`; don't hand-edit it. |
| `docs/README.md` | Map of all docs and the docs conventions. Read it first. |
| `docs/vision.md` | Problem, users, goals, non-goals, use cases. |
| `docs/roadmap.md` | Milestones and task checklists. |
| `docs/infra.md` | How Naka is shipped and where it runs (self-hosted only, ADR 0008). |
| `docs/architecture.html` | Self-contained page: architecture diagram and a step-through of one tool call. Update it when the request flow changes. |
| `docs/architecture/overview.md` | Components, request flow, open questions. |
| `docs/architecture/plugin-interface.md` | The accepted design for WASM rule plugins (ADR 0002). |
| `docs/architecture/security-model.md` | Threats handled and not handled. |
| `docs/decisions/` | Decision records (ADRs). Accepted ones are binding. |
| `docs/glossary.md` | Project vocabulary. Use these terms. |
| `examples/sandbox/` | Dockerfiles for running MCP servers in Naka's sandbox, such as the file server. |
| `docs/contributing.md` | Branching, commits, review, code style. |
| `docs/assets/logo/` | The Naka logo as SVG files, with a short guide to using it. |

When code is added, update this map in the same pull request.

## Source of truth

When sources disagree, trust them in this order: code, then accepted decision records, then the other docs, then the README. Fix the lower source in the same change, or flag the conflict to the human.

## Rules

1. **Never push to `main`.** Work on a new branch and open a pull request for human review. Never merge.
2. **Never add AI co-author lines to commits.** No `Co-Authored-By` trailer for any AI tool. Check every commit message before pushing.
3. **Don't invent.** Don't document commands, flags, config keys or APIs that don't exist in the code. Planned behaviour is written as "will", and marked **Proposed**.
4. **Respect decisions.** Don't go against an `Accepted` record in `docs/decisions/`. If you think one is wrong, say so; don't work around it. For a new big choice, draft a `Proposed` record from `docs/decisions/0000-template.md`.
5. **Docs move with code.** Update affected docs, the roadmap checklist and this file's map in the same pull request.
6. **Security first.** Never log, print or commit secrets. Changes touching identity, secrets, policy or plugins must update `docs/architecture/security-model.md`.
7. **Keep it readable.** The README stays human-first: plain language, no agent-only notes. Put agent-specific guidance here.
8. **Stay in scope.** Do only what the task asks. Note other problems in the pull request description instead of fixing them on the side.

## Before you open a pull request

- [ ] Branch is not `main`
- [ ] No `Co-Authored-By` lines for AI tools in any commit
- [ ] Docs, roadmap and this map updated if affected
- [ ] No secrets in code, logs, tests or fixtures
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass (see `docs/contributing.md`)
