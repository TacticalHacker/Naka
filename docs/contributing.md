# Contributing

> Status: Draft · Last updated: 2026-12-18

How we work on Naka. For now the contributors are Roshan and Nikhil; this page will grow when others join.

## Workflow

1. **Never push to `main`.** Every change goes on its own branch.
2. Name branches by type: `feat/...`, `fix/...`, `docs/...`, `chore/...`, `adr/...`.
3. Open a pull request into `main`. The other maintainer reviews it.
4. Keep pull requests small: one idea each. Big features are split across several.
5. The author merges once it's approved and checks pass.

## Commits

- Write the message in the imperative: "Add audit log writer", not "Added".
- One logical change per commit where practical.
- **No AI co-author lines.** Commits must not carry `Co-Authored-By` trailers for AI tools. Check before you push.

## Docs move with code

- A pull request that changes behaviour updates the affected docs in the same PR.
- A big technical choice gets a [decision record](decisions/README.md) before or with the code.
- When a milestone task is done, tick it in [roadmap.md](roadmap.md).
- Follow the [docs conventions](README.md#conventions).

## Code

The points below are **proposed** and will be confirmed when the first code lands.

- Rust stable, formatted with `rustfmt`, with `clippy` warnings fixed.
- Every public item has a doc comment saying what it does and why.
- Comments explain *why*, not *what*.
- Tests sit next to the code they test; integration tests in `tests/`.
- Never log secrets, even at debug level. See the [security model](architecture/security-model.md).

## Development setup

There is no code yet, so there is nothing to build. This section will list the exact steps (toolchain, build, test, run locally) with the first code pull request, and will only list commands that actually work.

## Using AI coding agents

AI agents are welcome. They should start at [AGENTS.md](../AGENTS.md), which points them to these same rules. The human who opens the pull request is responsible for everything in it.
