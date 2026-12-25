# Glossary

> Status: Draft · Last updated: 2026-12-25

Words we use across Naka's code and docs. Use these terms consistently; add new ones here when they appear.

| Term | Meaning |
| --- | --- |
| **Agent** | An AI application that calls tools: Claude, Cursor, or a custom program. In Naka, each agent has its own identity and rules. |
| **Allow-list** | The servers and tools one agent is permitted to use. Anything not on it is denied. |
| **Approval** | A person saying yes or no to a tool call that a rule marks `needs_approval`. Naka asks in the agent's app; see the [config reference](reference/config.md#approvals). |
| **Audit log** | Naka's ordered record of every tool call: who, what, inputs, decision, result, timing. |
| **Decision** | The result of the policy check for one call: *allow* or *deny*, with a reason. |
| **Decision record (ADR)** | A short document in [decisions/](decisions/README.md) explaining a big technical choice. |
| **Downstream** | The agent side of Naka. Agents are downstream clients. |
| **Elicitation** | An MCP request in which a server asks the agent's app to show the person a question. Naka uses it for approvals: Claude Code shows "Allow this call?" and sends back the answer. |
| **Fake server** | `naka-fake-server`, a tiny MCP server in this repo that exists only so the end-to-end tests can run the real `naka` program without Node.js or a network. |
| **Gateway** | What Naka is: a single entry point that sits between agents and MCP servers. |
| **MCP** | [Model Context Protocol](https://modelcontextprotocol.io/), the open protocol agents use to discover and call tools. |
| **MCP client** | The part of an agent that speaks MCP. Naka acts as an MCP client towards upstream servers. |
| **MCP server** | A program that offers tools (and other things) over MCP, such as a GitHub or database server. Naka acts as one MCP server towards agents. |
| **Naka** | This project. *Naka* is the word used in India for a roadside checkpoint. |
| **Plugin** | A WebAssembly module that adds a custom rule to the policy engine. |
| **Policy engine** | The part of Naka that decides allow or deny for each call, using allow-lists, rate limits and plugins. |
| **Rate limit** | A cap on how many calls an agent may make to a tool in a time window. |
| **Replay** | Stepping through an agent's past session, call by call, from the audit log. |
| **Sandbox** | A box a server runs inside (a Docker or gVisor container) that limits which folders and network it can reach. Optional per server; Docker works today, gVisor later. See [ADR 0009](decisions/0009-scope-and-sandbox.md). |
| **Secret injection** | Naka adding credentials to an upstream request, so the agent never holds them. |
| **Server ID** | The short name we give each upstream server in the config, such as `github`. Agents see its tools as `<server ID>__<tool>`. See [ADR 0006](decisions/0006-tool-naming.md). |
| **Session** | One stretch of an agent's work through Naka: the tool calls it makes from start to end. The unit shown in replay. This is Naka's own grouping, not an MCP connection: since protocol 2026-07-28, MCP has no sessions (see [ADR 0003](decisions/0003-mcp-transports.md)). How Naka will group calls into sessions is not decided yet. |
| **Tool** | One action an MCP server offers, such as `create_issue` or `run_query`. |
| **Tool call** | One request from an agent to run a tool with given inputs. |
| **Transport** | How MCP messages travel, for example stdio (a local process) or Streamable HTTP. |
| **Upstream** | The MCP server side of Naka. Real servers are upstream. |
| **WASM** | WebAssembly, a portable, sandboxed binary format that many languages can compile to. |
