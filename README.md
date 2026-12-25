<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo/naka-lockup-dark.svg">
    <img alt="Naka" src="docs/assets/logo/naka-lockup.svg" height="64">
  </picture>
</h1>

**A checkpoint between your AI agents and the tools they use.**

Naka is a small gateway, written in Rust, that sits between AI agents (Claude, Cursor, your own agents) and the MCP servers they call. Every tool call stops at Naka, gets checked against your rules, and is written to a log you can replay later.

> In India, a *naka* is a roadside checkpoint. Every vehicle stops, shows its papers, and is waved through or turned back. That is the whole idea.

> [!NOTE]
> **Naka is early.** It already works in front of several MCP servers at once on your own computer: your agent sees one list of tools, every call is checked against your rules, and everything shows up on a replay page. Calls that need your OK wait for you to allow them in Claude Code. Agents can also connect over HTTP with their own keys, and Naka holds their tokens, applies rate limits and runs your own WebAssembly rule plugins. It has no release yet: you build it from source. See [what works today](#what-works-today).

---

## The problem

Teams are wiring AI agents to dozens of MCP servers: GitHub, Jira, databases, email, internal APIs. Each agent gets its own copy of every token, and nobody can easily answer simple questions:

- Which agent closed that ticket at 2 AM, and why?
- Can this agent only *read* production, or can it delete too?
- Where do all these API tokens live, and how do we revoke them when someone leaves?
- Why did one agent call a paid API 4,000 times overnight?

## How it works

Instead of connecting each agent to each server, agents connect to Naka, and Naka connects to the servers.

```
   Claude ──┐                       ┌──▶ GitHub MCP server
   Cursor ──┼──▶  Naka  ────────────┼──▶ Jira MCP server
 your agent ┘     │  check rules    └──▶ Database MCP server
                  │  add secrets
                  └─ write to the audit log
```

If you know API gateways or a reverse proxy like Nginx, it's the same idea, for MCP tool calls instead of web requests. To the agent, Naka looks like an MCP server. To the real servers, Naka looks like an MCP client. In between, it decides what passes.

**Why the agent obeys Naka.** It doesn't know Naka's rules at all. You set the agent up to start Naka instead of the real server, and Naka starts the real server behind itself. Every message has to pass through Naka, so a call Naka doesn't forward never reaches the server; the agent only gets Naka's "denied" answer.

**What Naka can't stop.** Tools the agent has of its own, such as Claude Code's built-in file reading or shell, don't go through Naka. Naka protects most when it's the only way an agent can reach its tools.

**What Naka sees.** Only tool calls ("read this file", "search GitHub for X") and what comes back. Your conversation with the AI, and your prompts, never pass through Naka.

For every tool call, Naka:

1. **Check who is asking.** Each agent has its own identity and its own list of allowed tools.
2. **Apply your rules.** Built-in limits, plus rules you write as small WebAssembly plugins (for example, "block deletes outside 9 AM to 6 PM").
3. **Add the secrets.** Tokens live in Naka, never in the agent's prompt or config.
4. **Record it.** Every call, its inputs, the result and the decision go into an audit log you can replay step by step.

## What works today

| Works now | Still planned |
| --- | --- |
| Several MCP servers behind one Naka: one merged tool list, each call sent to the server that owns the tool | Sign-in for cloud AI apps (OAuth), see [shipping](docs/infra.md) |
| Two ways in: the agent starts Naka (stdio), or agents connect over HTTP with `naka serve`, each with its own key | |
| Allow-list per agent in `naka.toml`: allowed, held for your OK, or denied by default, and hidden from the agent's tool list | Approving from somewhere other than the agent's app, such as Slack |
| Approvals: a held call waits while Naka asks you in Claude Code; you allow it or it's refused | |
| Optional sandbox per server, Docker or gVisor: it sees only the folders you list, with no network unless you allow it | |
| Path rules: limit file tools to certain folders, and never touch names like `.env` | |
| Secrets kept in Naka: each server gets only its own tokens, and they're masked in the log | |
| Fails closed: anything Naka can't read is refused, never passed on | |
| Your own rules as WebAssembly plugins (`[[plugins]]`), with an example that allows mail only to company addresses | |
| Every message logged as JSON lines, in `/tmp/naka.log` (`%TEMP%\naka.log` on Windows) or the file you set in `[naka] log_file` | |
| `naka replay`: a local page showing each call, which server it was for, who decided, why, and which rule | |
| Rate limits per agent and tool, in `naka.toml` | |

## Quick start

You need [Rust](https://rustup.rs/), Node.js with [pnpm](https://pnpm.io/installation) (for the two example servers), and [Claude Code](https://claude.com/claude-code). From this folder:

1. **Build Naka:**
   ```bash
   cargo build -p naka
   ```
2. **Make your config** from the example. It starts two MCP servers, a file server (`files`) and a notes server (`memory`), and lets Claude list and read files only inside `~/Documents/Workspace`, never `.env` or key files:
   ```bash
   cp naka.example.toml naka.toml
   ```
3. **Add Naka to Claude Code.** The config file is all Naka needs; it starts the servers listed in it. (If you added the older `naka-fs` entry before, remove it first with `claude mcp remove naka-fs`.)
   ```bash
   claude mcp add naka -- "$PWD/target/debug/naka" "$PWD/naka.toml"
   ```
4. **Open the replay page** in a second terminal, and leave it running:
   ```bash
   cargo run -p naka -- replay
   ```
   Then open http://127.0.0.1:7878. If you set `[naka] log_file` in your config, run `cargo run -p naka -- replay naka.toml` instead, so the page reads that file.
5. **Start `claude` in this folder** and ask it to use the naka tools. Claude sees every tool as `<server>__<tool>`, such as `files__read_text_file` and `memory__read_graph`. Try listing a folder in `~/Documents/Workspace` (allowed), reading a file somewhere else in Documents (denied: outside the folder), reading a `.env` file (denied: on the deny list), reading the notes graph (allowed, from the other server), or saving a note (held: Claude Code asks you whether to allow it). Each call shows up on the replay page, saying which server it was for, who decided, why, and which line of `naka.toml` decided it.

### On Windows

Naka also runs straight from Windows Command Prompt or PowerShell, without WSL. Install [Rust](https://rustup.rs/) with `rustup-init.exe` (it offers to install the Visual Studio C++ build tools Rust needs), Node.js and Claude Code, then from this folder in Command Prompt:

1. **Build Naka:**
   ```bat
   cargo build -p naka
   ```
2. **Make your config**, and the folder the example lets Claude read. On Windows `~` means your user folder, so `~/Documents/Workspace` is `C:\Users\<you>\Documents\Workspace`:
   ```bat
   copy naka.example.toml naka.toml
   mkdir "%USERPROFILE%\Documents\Workspace"
   ```
   If OneDrive keeps your Documents folder, the one you see in Explorer may be `C:\Users\<you>\OneDrive\Documents` instead. Then put that folder's full path in `naka.toml` in place of `~/Documents` (in the `files` server's `args`) and `~/Documents/Workspace` (in `allow_under`), such as `'C:\Users\<you>\OneDrive\Documents\Workspace'`. Single quotes in TOML keep the backslashes as they are.
3. **Add Naka to Claude Code.** `%CD%` is the current folder in Command Prompt (in PowerShell, use `$PWD`):
   ```bat
   claude mcp add naka -- "%CD%\target\debug\naka.exe" "%CD%\naka.toml"
   ```
4. **Open the replay page** in a second window, and leave it running:
   ```bat
   cargo run -p naka -- replay
   ```
   Then open http://127.0.0.1:7878. The log is `%TEMP%\naka.log`, usually `C:\Users\<you>\AppData\Local\Temp\naka.log`.
5. **Start `claude` in this folder** and try the same calls as above.

Naka finds `pnpm` on Windows even though it is really `pnpm.cmd`, so the example config works unchanged.

Every config key is described in the [config reference](docs/reference/config.md). More detail on building and testing is in [contributing.md](docs/contributing.md#development-setup).

> [!WARNING]
> The log holds everything that passes through, including file names and contents. It stays on your machine, and the replay page only opens on your own computer. Don't share the log.

## What it will do

| Feature | What it means for you |
| --- | --- |
| One address for all tools | Point every agent at Naka instead of configuring each server everywhere. |
| Per-agent allow-lists | Agent A can read GitHub; agent B can also open pull requests. |
| Approvals | Risky calls wait for a person to say yes, and the replay shows who did. |
| Sandbox per server | Run a server in a box that can only see the folders and network you allow. |
| Secrets kept out of prompts | Agents never see tokens, so a leaked prompt leaks nothing. |
| Rate limits | Stop a looping agent at 50 calls instead of 4,000. |
| Rules as WASM plugins | Write your own checks in any language that compiles to WebAssembly. |
| Audit log and replay | See exactly what an agent did, in order, with inputs and results. |

## How you'll get it

Naka will ship as one small program: no Rust, database or extra service needed to run it. You run your own copy; we don't run a hosted Naka ([ADR 0008](docs/decisions/0008-self-hosted-only.md)). The plan is ready-made downloads for Mac, Linux and Windows on GitHub Releases with a one-line install script, a Homebrew tap, and `cargo install naka`, with a Docker image later for teams. The release setup is ready (dist, [ADR 0010](docs/decisions/0010-releases-with-dist.md)), but nothing is published yet: the maintainers publish by pushing a version tag. Details are in [docs/infra.md](docs/infra.md).

## Who it's for

- **Dev teams using AI coding tools** who want one place to manage tokens and access.
- **Anyone putting agents near production** who needs "read-only unless approved".
- **Regulated teams** (banks, hospitals) who need a record of every action AI took on customer data.
- **People building MCP servers** who want to see how agents actually use their tools.

More detail and real scenarios are in [docs/vision.md](docs/vision.md#use-cases).

## Roadmap

A first version over roughly two months:

| Weeks | Milestone |
| --- | --- |
| 1-2 | A proxy that forwards MCP calls to several servers and logs each one. **Done:** stdio and HTTP. |
| 3-4 | Per-agent allow-lists, approvals, and secrets added by the gateway. **Done:** agent keys, allow-lists, path rules, approvals, rate limits and secrets. |
| 5-6 | An optional sandbox per server, then rules written as WASM plugins. **Done:** Docker and gVisor sandboxes, WASM plugins with an example. |
| 7-8 | A web page that replays what an agent did, a launch post and a demo video. **Started:** `naka replay` works locally and the release setup is ready; the launch post and video are still to do. |

Details and progress: [docs/roadmap.md](docs/roadmap.md).

## Documentation

| Read this | To learn |
| --- | --- |
| [Vision](docs/vision.md) | Why Naka exists, who it's for, what it won't do |
| [Roadmap](docs/roadmap.md) | What we're building, in what order |
| [Architecture page](docs/architecture.html) | The flow of one tool call as a diagram you can step through. GitHub shows the HTML source, so open the file in a browser from your clone |
| [Architecture](docs/architecture/overview.md) | How the pieces fit together |
| [Shipping](docs/infra.md) | How Naka will be released and installed, and how cloud AI apps will reach it |
| [Config reference](docs/reference/config.md) | Every key in `naka.toml` |
| [Security model](docs/architecture/security-model.md) | What Naka protects against, and what it doesn't |
| [Decisions](docs/decisions/README.md) | Why we made the big choices (Rust, WASM, ...) |
| [Glossary](docs/glossary.md) | The words we use and what they mean |
| [Contributing](docs/contributing.md) | How we work on this repo |

The full map is in [docs/README.md](docs/README.md). If you use an AI coding agent on this repo, it should start at [AGENTS.md](AGENTS.md).

## Who's building it

Naka is a [Tactical Hacker](https://tacticalhacker.github.io/) project by [Roshan](https://github.com/roshan-raj) and [Nikhil](https://github.com/nikhil-amin).

## Licence

Naka is licensed under either of

- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT License](LICENSE-MIT)

at your option. This is the same choice most Rust projects offer.

Unless you say otherwise, any contribution you submit for inclusion in Naka is licensed the same way, under both, with no extra terms or conditions.
