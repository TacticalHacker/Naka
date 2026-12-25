# 0010. Ship releases with dist (formerly cargo-dist)

- **Status:** Accepted
- **Date:** 2026-12-25
- **Deciders:** Roshan (accepted 2026-12-25; Roshan decides Naka on his own from this date)

## Context

Today the only way to run Naka is to clone the repo and run `cargo build`, which needs Rust. [infra.md](../infra.md) plans for people to get it without Rust: a download from GitHub Releases, a one-line install script, Homebrew, and `cargo install` for people who already have Rust. [ADR 0008](0008-self-hosted-only.md) says everyone runs their own Naka, so these are the only ways in.

We need to build Naka for each system (macOS on Apple and Intel chips, Linux, Windows) on every release, without someone doing it by hand on their own computer.

What we found (checked 2026-12-25):

- **dist** (it was called cargo-dist until 2025, and the crate is still `cargo-dist`) is a tool from axo for exactly this. You run `dist init` once; it writes a GitHub Actions workflow. Pushing a tag such as `v0.1.0` then builds every target, makes a GitHub Release with the files, and writes a shell and a PowerShell install script and a Homebrew formula.
- Latest version 0.33.1, released 2026-10-21. Releases came in May, September and October 2026, so it's still maintained, though at a slower pace than in 2024.
- The names `naka` and `naka-core` are free on crates.io.

## Decision

Use **dist** for GitHub Releases, the install scripts and a Homebrew tap (a `homebrew-tap` repo under TacticalHacker). Publish to crates.io by hand with `cargo publish`, `naka-core` first, then `naka`, from the same tag. Build these targets: macOS (Apple and Intel), Linux (x86-64 and ARM) and Windows (x86-64).

Releases come only from a tag on `main`, after CI has passed on that commit. The first release is `v0.1.0`, once milestone 1 is finished.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **dist (proposed)** | One tool for releases, install scripts and Homebrew; writes the workflow for us; widely used for Rust CLIs | Another tool to learn and keep up to date; its generated workflow is long and best not hand-edited |
| Our own GitHub Actions workflow (a build matrix plus a release step) | Full control; nothing extra to learn beyond Actions | We'd write and maintain the install scripts and Homebrew formula ourselves |
| cargo-binstall only (people run `cargo binstall naka`) | No release work beyond uploading files | Needs Rust's tools installed first, which is what we're trying to avoid |
| crates.io only (`cargo install naka`) | Nothing to set up | Needs Rust and a full build on every computer, several minutes each |

## Consequences

- We add `[workspace.metadata.dist]` (or `dist-workspace.toml`) and a `release.yml` workflow, both written by `dist init`.
- `naka-core` and `naka` need a version, a description and a repository link in their `Cargo.toml` before crates.io accepts them. `naka-fake-server` stays `publish = false`.
- Releases are unsigned at first. macOS may warn when a downloaded program is opened; the install script avoids that. Signing can come later.
- Someone must create the `homebrew-tap` repo and give the release workflow a token to push to it. That's a setting on GitHub, done by a person.

## Links

- [infra.md](../infra.md)
- [ADR 0008: self-hosted only](0008-self-hosted-only.md)
- dist releases: https://github.com/axodotdev/cargo-dist/releases
