# Naka

**A checkpoint between your AI agents and the tools they use.**

Naka is a small gateway, written in Rust, that sits between AI agents (Claude, Cursor, your own agents) and the MCP servers they call. Every tool call stops at Naka, gets checked against your rules, and is written to a log you can replay later.

> In India, a *naka* is a roadside checkpoint. Every vehicle stops, shows its papers, and is waved through or turned back. That is the whole idea.

> [!NOTE]
> **Naka is at the very start.** The first code is an early proxy: it sits in front of one MCP server, refuses tool calls that aren't on an allow-list in `naka.toml`, logs every message, and shows the log as a local replay page. Most of what's below is still planned, and the feature list describes what we are building, not what exists. To try the proxy, see [Development setup](docs/contributing.md#development-setup).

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

For every tool call, Naka will:

1. **Check who is asking.** Each agent has its own identity and its own list of allowed tools.
2. **Apply your rules.** Built-in limits, plus rules you write as small WebAssembly plugins (for example, "block deletes outside 9 AM to 6 PM").
3. **Add the secrets.** Tokens live in Naka, never in the agent's prompt or config.
4. **Record it.** Every call, its inputs, the result and the decision go into an audit log you can replay step by step.

## What it will do

| Feature | What it means for you |
| --- | --- |
| One address for all tools | Point every agent at Naka instead of configuring each server everywhere. |
| Per-agent allow-lists | Agent A can read GitHub; agent B can also open pull requests. |
| Secrets kept out of prompts | Agents never see tokens, so a leaked prompt leaks nothing. |
| Rate limits | Stop a looping agent at 50 calls instead of 4,000. |
| Rules as WASM plugins | Write your own checks in any language that compiles to WebAssembly. |
| Audit log and replay | See exactly what an agent did, in order, with inputs and results. |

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
| 1-2 | A proxy that forwards MCP calls to several servers and logs each one |
| 3-4 | Per-agent allow-lists, and secrets added by the gateway |
| 5-6 | Rules written as WASM plugins |
| 7-8 | A web page that replays what an agent did, a launch post and a demo video |

Details and progress: [docs/roadmap.md](docs/roadmap.md).

## Documentation

| Read this | To learn |
| --- | --- |
| [Vision](docs/vision.md) | Why Naka exists, who it's for, what it won't do |
| [Roadmap](docs/roadmap.md) | What we're building, in what order |
| [Architecture](docs/architecture/overview.md) | How the pieces fit together |
| [Security model](docs/architecture/security-model.md) | What Naka protects against, and what it doesn't |
| [Decisions](docs/decisions/README.md) | Why we made the big choices (Rust, WASM, ...) |
| [Glossary](docs/glossary.md) | The words we use and what they mean |
| [Contributing](docs/contributing.md) | How we work on this repo |

The full map is in [docs/README.md](docs/README.md). If you use an AI coding agent on this repo, it should start at [AGENTS.md](AGENTS.md).

## Who's building it

Naka is a [Tactical Hacker](https://tacticalhacker.github.io/) project by [Roshan](https://github.com/roshan-raj) and [Nikhil](https://github.com/nikhil-amin).

## Licence

Not chosen yet.
