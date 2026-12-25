# Contributing

> Status: Draft · Last updated: 2026-12-25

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

The points below are **proposed** and will be confirmed as the code grows.

- Rust stable, formatted with `rustfmt`, with `clippy` warnings fixed.
- Never print to stdout. With stdio, stdout is the MCP channel back to the agent, so stray output breaks it. Use the log, or `eprintln!` for messages to people.
- Every public item has a doc comment saying what it does and why.
- Comments explain *why*, not *what*.
- Tests sit next to the code they test; integration tests in `tests/`.
- Never log secrets, even at debug level. See the [security model](architecture/security-model.md).

## Development setup

You need the stable Rust toolchain ([rustup](https://rustup.rs/)). For the try-it step you also need Node.js, because the example MCP servers run with `pnpm dlx` ([install pnpm](https://pnpm.io/installation)).

| To | Run | You should see |
| --- | --- | --- |
| Build | `cargo build` | `Finished` and a program at `target/debug/naka` (`target\debug\naka.exe` on Windows) |
| Test | `cargo test` (once: `rustup target add wasm32-unknown-unknown`, for the example plugin the tests build) | `test result: ok` for each crate. This includes `crates/naka/tests/end_to_end.rs`, which runs the real `naka` program in front of `naka-fake-server`, so it needs no Node.js or network. |
| Lint | `cargo clippy --all-targets -- -D warnings` | No warnings |
| Format | `cargo fmt` (or `cargo fmt --check` to only look) | No output when nothing needs changing |

The same commands work in Windows Command Prompt and PowerShell. CI only runs on Linux (see [Windows](#windows) below).

Run all of these before you open a pull request. CI runs the same four on every pull request into `main`, and on `main` after each merge ([.github/workflows/ci.yml](../.github/workflows/ci.yml)). CI adds `--locked`, which fails if `Cargo.lock` doesn't match `Cargo.toml`, so commit `Cargo.lock` whenever you change dependencies. After each run, CI posts a summary as one comment on the pull request, edited on every push: each check's result, test counts per crate, and the names of any failed tests. The same summary is on the run's Summary page. Merge only when the CI check is green.

### Try the proxy with Claude Code

1. Copy the example config: `cp naka.example.toml naka.toml`. It starts two servers, `files` and `memory`. Change the servers or the allow-list if you like; every key is in the [config reference](reference/config.md).
2. Build: `cargo build`.
3. Add Naka to Claude Code as an MCP server, from the repo folder. The config file is the only argument:

   ```bash
   claude mcp add naka -- "$PWD/target/debug/naka" "$PWD/naka.toml"
   ```

4. In another terminal, watch every message pass: `tail -F /tmp/naka.log` (on Windows, see [Windows](#windows)). Each line is one JSON message; `"direction":"blocked"` marks calls Naka answered itself. Naka's own start-up lines (which servers started, how many tools) go to stderr, which Claude Code keeps with its MCP server logs (run `claude --debug` to see them).
5. Start `claude` in the repo folder and try a few calls. With the example config, listing and reading inside `~/Documents/Workspace` work, and so does reading the `memory` server's notes; anything elsewhere in Documents, and any `.env` or `*.pem` file, is refused.

The log holds full messages, file names and contents included, so don't share it or commit it.

### Windows

Naka builds, tests and runs natively on Windows, from Command Prompt or PowerShell. What is different there:

| What | macOS and Linux | Windows |
| --- | --- | --- |
| Log file | `/tmp/naka.log` | `%TEMP%\naka.log`, usually `C:\Users\<you>\AppData\Local\Temp\naka.log` |
| `~` in the config | `HOME` | `USERPROFILE`, such as `C:\Users\<you>` (then `HOME` if that's missing) |
| A server `command` like `pnpm` | Found in `PATH` | Found in `PATH` with each extension in `PATHEXT`, so `pnpm` finds `pnpm.cmd` |
| `allow_under` | `/...` or `~/...` | `C:\...`, `C:/...`, `~/...` or `~\...`. A path with no drive, like `\work`, is refused. |

The try-it steps in Command Prompt:

```bat
copy naka.example.toml naka.toml
mkdir "%USERPROFILE%\Documents\Workspace"
cargo build
claude mcp add naka -- "%CD%\target\debug\naka.exe" "%CD%\naka.toml"
```

To watch the log in PowerShell: `Get-Content -Wait "$env:TEMP\naka.log"`.

CI runs on Linux only: the repo is private, so every job costs minutes, and Windows minutes cost twice as much. Some tests are marked `#[cfg(windows)]` and only run when someone runs `cargo test` on Windows, so please do that before merging a change to `paths.rs` or `upstream.rs`. You can at least check that the Windows build compiles from Linux or WSL, without a Windows machine:

```bash
rustup target add x86_64-pc-windows-gnu
cargo clippy --all-targets --target x86_64-pc-windows-gnu -- -D warnings
```

### See the replay page

While Naka runs (or after), in another terminal from the repo folder:

```bash
cargo run -p naka -- replay            # reads /tmp/naka.log (%TEMP%\naka.log on Windows)
cargo run -p naka -- replay naka.toml  # reads the log file set in naka.toml's [naka] table
cargo run -p naka -- replay other.log  # or any other log file
```

Open http://127.0.0.1:7878. The strip at the top shows who was talking in that run: the agent app, the agent name Naka checked calls as (with the config file), and the MCP server. Each tool call is a card, coloured by what Naka did (allowed, denied, held, invalid), with one sentence saying who decided and why, and the part of the config that decided it. A call Naka allowed but the server refused says so in red. Click a card to see its arguments, the result, and the raw messages. "How to read this page" on the page explains the colours. Tick "Show other messages" to see the handshake and tool lists too. The page refreshes every 2 seconds, and the menu at the top switches between runs. Press Ctrl+C to stop it.

The page only listens on your own machine (127.0.0.1), because the log holds file contents.

## Using AI coding agents

AI agents are welcome. They should start at [AGENTS.md](../AGENTS.md), which points them to these same rules. The human who opens the pull request is responsible for everything in it.
