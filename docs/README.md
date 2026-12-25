# Naka documentation

This folder is the long-term memory of the project. It is written for people first, and kept tidy enough that AI coding agents can follow it too.

## Map

| Path | What's in it | Changes how often |
| --- | --- | --- |
| [vision.md](vision.md) | The problem, who Naka is for, goals, non-goals, use cases | Rarely |
| [roadmap.md](roadmap.md) | Milestones, what's done, what's next | Every milestone |
| [infra.md](infra.md) | How Naka is released and installed, and where it runs | When the shipping plan changes |
| [architecture.html](architecture.html) | One page with the architecture diagram and a step-through of a tool call; open it in a browser | When the request flow changes |
| [architecture/overview.md](architecture/overview.md) | Components, request flow, open design questions | As the design firms up |
| [architecture/security-model.md](architecture/security-model.md) | What Naka defends against, and what it doesn't | As the design firms up |
| [architecture/plugin-interface.md](architecture/plugin-interface.md) | The design for WASM rule plugins (ADR 0002): what a plugin sees and answers | When the plugin interface changes |
| [decisions/](decisions/README.md) | Decision records (ADRs): one file per big choice, never rewritten | When a big choice is made |
| [glossary.md](glossary.md) | Words used across the project | When a new term appears |
| [contributing.md](contributing.md) | How we branch, review, commit and keep docs current | Rarely |
| [reference/config.md](reference/config.md) | Every key in `naka.toml` | Whenever a config key changes |
| [assets/logo/](assets/logo/README.md) | The Naka logo files, colours and how to use them | Rarely |

New folders are added only when there is something to put in them. Expected later: `guides/` (how to run and configure Naka), and more `reference/` pages (plugin API, log format).

## Conventions

- **Status line.** Every doc starts with a line like `> Status: Draft · Last updated: 2026-12-18`. Status is one of `Draft`, `Current` or `Outdated`.
- **Decided vs proposed.** Anything not yet agreed is marked **Proposed**. Only decision records in `decisions/` with status `Accepted` are settled.
- **No pretend commands.** Docs never show a command, flag or API as working until the code exists. Planned behaviour is written as "will", not "does".
- **Docs move with code.** A pull request that changes behaviour updates the docs it affects in the same PR.
- **Short and plain.** Plain English, short sections, tables for anything with more than three items. Link to the source of truth instead of copying it.
- **Dates** are written as `YYYY-MM-DD`.

## Where the truth lives

When two places disagree, trust them in this order:

1. The code (once there is code).
2. Accepted decision records in [decisions/](decisions/README.md).
3. The other docs in this folder.
4. The top-level [README](../README.md), which is a summary.

If you find a disagreement, fix the lower one in the same PR, or open an issue.
