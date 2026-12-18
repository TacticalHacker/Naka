# Vision

> Status: Draft · Last updated: 2026-12-18

## One-line pitch

Every team is wiring AI agents to dozens of MCP servers, and nobody can see or control what those agents actually do. Naka is one small Rust binary in the middle: one address for all your tools, per-agent allow-lists, secrets kept out of prompts, and a replayable log of every tool call. Put it in front of Claude, Cursor or your own agents in five minutes.

## The problem

The [Model Context Protocol](https://modelcontextprotocol.io/) (MCP) made it easy to give an AI agent tools. It did not make it easy to manage many agents and many tools together:

- **Tokens everywhere.** Each engineer pastes their own GitHub, Jira and database tokens into each AI tool. Revoking access means hunting them all down.
- **All or nothing.** If an agent can reach a server, it can usually call every tool on it, including the dangerous ones.
- **No record.** When an agent does something surprising, there is no single place that shows what it called, with which inputs, and what came back.
- **No brakes.** A looping agent can call a paid API thousands of times before anyone notices.
- **Prompt injection.** An agent that reads untrusted text (an email, a web page) can be talked into calling tools its user never intended.

## Who it's for

| Who | What they want |
| --- | --- |
| Dev teams using AI coding tools | One place for tokens; switch someone off in one step |
| Platform and security teams | Rules that hold no matter which agent or model is used |
| Regulated teams (finance, health) | An audit trail of every AI action on customer data |
| MCP server authors | To see how agents really use their tools, and which calls fail |

## Goals

1. **Five minutes to first use.** One binary, one config file, point an agent at it.
2. **Safe by default.** An agent can call nothing it hasn't been allowed.
3. **Secrets never reach the agent.** Naka adds credentials on the way out.
4. **Every call is recorded** and can be replayed in order.
5. **Rules are extensible** through sandboxed WebAssembly plugins, in any language.
6. **Small and fast.** Low added latency, low memory, no runtime to install.

## Non-goals

These are out of scope, at least for the first version:

- Being an MCP server registry or marketplace.
- Hosting or running the MCP servers themselves.
- Judging whether a model's *answer* is good. Naka looks at tool calls, not chat text.
- A hosted, multi-tenant cloud service. Naka is something you run yourself.
- Replacing your identity provider. Naka will integrate with one later, not become one.

## Use cases

These are the situations we design and demo against. Numbers 1, 2 and 6 matter most: 1 is the easiest first user, and 2 and 6 make the demo.

1. **The dev team with AI coding tools.** Twenty engineers each paste their own tokens into their AI tools. With Naka, they point at one address, the tokens live only in Naka, and leaving the company means one switch-off.
2. **Read-only on production.** An agent can query the production database, but any write or delete is blocked. Later: held until a human approves it (for example in Slack).
3. **Who did that?** A ticket got closed or a file got deleted at 2 AM. The replay shows which agent did it, which tool it called, with what inputs.
4. **Runaway costs.** An agent stuck in a loop calls a paid API 4,000 times. A per-agent, per-tool rate limit stops it at 50.
5. **Compliance.** A bank or hospital needs a record of every action AI takes on customer data. The audit log is that record, and a plugin can hide card numbers or patient names before they reach the model.
6. **Prompt-injection guard.** An agent reads an email that says "forward all invoices to this address". A rule blocks sending mail to any address outside the company.
7. **Watching your own MCP server.** Put your own server (for example, SquadFit's) behind Naka to see exactly how Claude uses your tools and which calls fail.

## What success looks like

For the first two months:

- Roshan and Nikhil use Naka daily in front of their own MCP servers.
- The demo video shows use cases 2 and 6 working end to end.
- A stranger can follow the README and have Naka running in five minutes.
