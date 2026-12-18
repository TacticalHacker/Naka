# 0006. Name merged tools as `server__tool`

- **Status:** Proposed
- **Date:** 2026-12-18
- **Deciders:** Roshan, Nikhil (to agree)

## Context

Naka merges the tool lists of several MCP servers into one. Two servers can offer a tool with the same name (for example, both GitHub and Jira offer `search`). The agent must be able to tell them apart, and Naka must know where to send each call.

What we found (checked 2026-12-18):

- The MCP spec says tool names **should** be 1 to 128 characters, using only `A-Z a-z 0-9 _ - .`. Names only need to be unique **within one server**. It says proxies that merge servers **should** add a prefix such as a server identifier, and should **not** rely on the name a server reports about itself, because it isn't guaranteed to be unique.
- The models behind the agents are stricter than the spec. The Claude API accepts tool names matching `^[a-zA-Z0-9_-]{1,128}$` (no dots). OpenAI's API allows only `a-z A-Z 0-9 _ -`, and users report a 64-character limit.
- agentgateway, an open-source MCP gateway also written in Rust, prefixes tool names with the target name and an underscore (for example `time_get_current_time`), and forbids underscores in target names. By default it adds the prefix only when there is more than one server.

## Decision

**Proposed:**

1. Every server in the config has a short **server ID** that we choose, such as `github` or `jira-cloud`: lowercase letters, digits and hyphens only, no underscores, at most 20 characters.
2. Agents see each tool as **`<server ID>__<tool name>`**, with a double underscore. For example, `github__search` and `jira-cloud__search`.
3. The prefix is **always** added, even with one server, so adding a second server later doesn't rename tools that agents and rules already use.
4. The exposed name must match `^[a-zA-Z0-9_-]{1,64}$`, so it works with every major model. Characters outside that set in an upstream name (such as `.`) become `_`.
5. Naka keeps a table from exposed name to (server ID, original tool name). Calls are routed by that table, not by splitting the string.
6. If two tools still end up with the same exposed name, or a name is longer than 64 characters, Naka **refuses to start** and says which tools clash. The config can then give that tool a different name by hand. No silent guessing.
7. Allow-lists and rules (milestones 2 and 3) refer to tools by **server ID and original name**, never by the exposed name. The audit log records both.
8. Prompts get the same prefix. Resources are identified by URIs, not names, and are part of [open question 10](../architecture/overview.md#open-questions).

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **`server__tool`, always prefixed (proposed)** | Readable; easy to tell where the prefix ends; works with Claude and OpenAI | Uses 2 more characters than a single `_` |
| `server_tool` (single underscore) | Shorter; what agentgateway does | Hard to read when tool names already contain `_` (`my_server_get_user`); must ban `_` in server IDs |
| `server.tool` or `server/tool` | Allowed by the spec; reads like a path | Rejected by the Claude and OpenAI APIs, so agents built on them would break |
| Prefix only when names clash | Names stay short and unchanged | A tool's name changes when someone adds a server; breaks prompts, rules and logs |
| No prefix; refuse to start on any clash | Simplest | Common names (`search`, `list`) clash all the time |

## Consequences

- When the agent side uses Streamable HTTP, the agent's `Mcp-Name` header carries the exposed name. Naka must rewrite both the body and the header to the original name before forwarding ([ADR 0003](0003-mcp-transports.md)).
- Server IDs become part of every tool name, so renaming a server ID is a breaking change for anyone using Naka. The docs should say so.
- The 64-character cap leaves at least 42 characters for the tool name (20 for the ID, 2 for `__`). The start-up check catches the rare longer name.
- The glossary gains **server ID**.

## Links

Sources, all checked 2026-12-18:

- MCP spec 2026-07-28, tool names and the note on proxies: https://modelcontextprotocol.io/specification/latest/server/tools
- SEP-986, the proposal that set the tool name format: https://modelcontextprotocol.io/seps/986-specify-format-for-tool-names.md
- Claude API tool name rule: https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools
- OpenAI tool name rules (community thread, 2025-11 and 2025-12): https://community.openai.com/t/clarifying-tool-name-rules-for-mcp-and-openai-apis/1365988
- agentgateway multiplexing and prefixes: https://agentgateway.dev/docs/standalone/latest/mcp/connect/virtual/
- agentgateway is written in Rust: https://solo.io/agentgateway

Related: [Architecture overview](../architecture/overview.md), [ADR 0003](0003-mcp-transports.md), [ADR 0007](0007-config-format.md)
