# AGENTS.md

Instructions for AI coding agents working in this repository. Humans should start at [README.md](README.md).

## What this project is

Naka is a gateway written in Rust that sits between AI agents and MCP servers. It gives agents one endpoint for all tools, enforces per-agent allow-lists and rate limits, injects secrets so agents never hold them, runs custom rules as WebAssembly plugins, and records every tool call in an audit log that can be replayed.

**Current state: design only. No code exists yet.** Check [docs/roadmap.md](docs/roadmap.md) for the current milestone before starting work.

## Repository map

| Path | Contents |
| --- | --- |
| `README.md` | Human-facing overview. A summary, not the source of truth. |
| `AGENTS.md` | This file. |
| `CLAUDE.md` | Points Claude Code to this file. |
| `docs/README.md` | Map of all docs and the docs conventions. Read it first. |
| `docs/vision.md` | Problem, users, goals, non-goals, use cases. |
| `docs/roadmap.md` | Milestones and task checklists. |
| `docs/architecture/overview.md` | Components, request flow, open questions. |
| `docs/architecture/security-model.md` | Threats handled and not handled. |
| `docs/decisions/` | Decision records (ADRs). Accepted ones are binding. |
| `docs/glossary.md` | Project vocabulary. Use these terms. |
| `docs/contributing.md` | Branching, commits, review, code style. |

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
- [ ] Build, test and lint commands pass (once they exist; see `docs/contributing.md`)
