# Config reference

> Status: Current · Last updated: 2026-12-23

Every key Naka reads from its config file today. The file is TOML ([ADR 0007](../decisions/0007-config-format.md)), and its path is the only argument to `naka`:

```text
naka <config file>
```

Start from [`naka.example.toml`](../../naka.example.toml) at the top of the repo.

## Checks at start-up

Naka reads and checks the whole file before it starts any server. It refuses to start, with a message naming the problem, when:

- the file can't be read
- it isn't valid TOML
- it has a key not listed on this page, such as a typo (`alowed_tools`)
- a required key is missing, or there are no `[servers.<id>]` tables
- a server ID isn't 1 to 20 lowercase letters, digits and hyphens
- two `[[agents]]` blocks have the same `agent` name
- a rule names a tool without its server (`read_text_file` instead of `files/read_text_file`), or on a server that has no `[servers.<id>]` table
- a path rule is empty, has an `allow_under` folder that isn't a full path (`/work`, or `C:\work` on Windows) and doesn't start with `~/`, or covers a tool that isn't in `allowed_tools`

Then it starts each server, in server ID order, and asks for its tools. It refuses to start if a server can't be started, doesn't finish its start-up within 2 minutes, or if two tools would get the same name (see [Tool names](#tool-names)).

## `[servers.<id>]`

**Required, at least one.** The MCP servers Naka starts and sits in front of, one table each. `<id>` is your name for the server, its **server ID**: 1 to 20 lowercase letters, digits and hyphens, such as `files` or `jira-cloud`. Rules and the replay page refer to the server by it.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `command` | string | Yes | The program to run, such as `pnpm`. On Windows, a name with no extension is also looked for with each extension in `PATHEXT`, so `pnpm` finds `pnpm.cmd`. |
| `args` | list of strings | No (default empty) | Its arguments. A leading `~/` (or a lone `~`) is turned into your home folder, since Naka runs the program directly, without a shell to do it. The home folder is `HOME`, or `USERPROFILE` on Windows, where `~\` works too. |

Each server runs as Naka's child program, with Naka's environment, and stops when Naka stops.

Example:

```toml
[servers.files]
command = "pnpm"
args = ["dlx", "@modelcontextprotocol/server-filesystem", "~/Documents"]

[servers.memory]
command = "pnpm"
args = ["dlx", "@modelcontextprotocol/server-memory"]
```

## `[[agents]]`

**Required.** One block per agent, listing the tools it may call. Calls are denied by default: any tool not listed in `allowed_tools` or `needs_approval` is refused.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent` | string | Yes | The agent's name. Until agents get their own identity (milestone 2), Naka checks every call as `claude`, so you need a block with this name. |
| `allowed_tools` | list of strings | Yes | Tools the agent may call, each as `<server ID>/<tool>`, such as `files/list_directory`. |
| `needs_approval` | list of strings | No (default empty) | Tools that need a person's OK, named the same way. See [Approvals](#approvals). |

Example:

```toml
[[agents]]
agent = "claude"
allowed_tools = ["files/list_directory", "files/list_allowed_directories", "memory/read_graph"]
needs_approval = ["files/write_file", "memory/create_entities"]
```

### Approvals

When the agent calls a tool on its `needs_approval` list, Naka holds the call and asks you in the agent's app, using MCP's built-in way for a server to ask the user a question (called *elicitation*). Claude Code shows it as a small form with the agent, the tool, the server, the arguments and the rule. The call runs only if you tick **Allow this call** and accept. It is refused if you decline, close the question, accept without ticking the box, or nobody answers within 10 minutes. The agent then gets a "Naka did not run this call" message saying why.

If the agent's app doesn't support these questions, Naka refuses the call straight away with a "holding this call" message, as before. Path rules don't apply to `needs_approval` tools: you see the arguments in the question and decide.

### `[[agents.path_rules]]`

**Optional.** Extra checks on the file paths inside calls to allowed tools. Each block belongs to the `[[agents]]` block written just above it. When a call matches several path rules, it must pass all of them.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `tools` | list of strings | Yes | Tools this rule covers, as `<server ID>/<tool>`. Each must also be in the agent's `allowed_tools`. |
| `arguments` | list of strings | Yes | Names of the arguments that hold paths, such as `path`. Each may be one string or a list of strings. A call missing one of them is refused. |
| `allow_under` | list of strings | Yes | Folders every path must be inside. Each is a full path (`/work`, or `C:\work` on Windows) or starts with `~/` (your home folder). In TOML, write a Windows path in single quotes, such as `'C:\work'`, so the backslashes stay as they are. |
| `deny_names` | list of strings | No (default empty) | Names no part of the path may have. `*` matches any run of characters, so `*.pem` matches `server.pem`. Case is ignored. A folder name such as `.ssh` blocks everything inside it. |

Before comparing, Naka expands `~/`, removes `.` and `..`, and follows links, so `~/Documents/Workspace/../../.ssh/id_rsa` and a link that points outside the folder are both caught. Relative paths are refused. On Windows, so is a path with no drive (`\work`), and a path with a `:` inside a name (`notes.txt:hidden`, which reads a hidden stream in the file), and `deny_names` also catches names with dots or spaces added at the end (`.env.`), because Windows drops those and opens `.env`.

Example:

```toml
[[agents.path_rules]]
tools = ["files/list_directory", "files/read_text_file"]
arguments = ["path"]
allow_under = ["~/Documents/Workspace"]
deny_names = [".env", ".env.*", "*.pem", "*.key", ".ssh", ".aws"]
```

## Tool names

Two servers can have tools with the same name, so each tool has two names ([ADR 0006](../decisions/0006-tool-naming.md)):

| Where | Form | Example |
| --- | --- | --- |
| What the agent sees and calls | `<server ID>__<tool>` (two underscores) | `files__read_text_file` |
| What you write in `naka.toml` rules | `<server ID>/<tool>` | `files/read_text_file` |

The tool part is the server's own name for it. In what the agent sees, any character other than letters, digits, `_` and `-` becomes `_`, because AI models refuse tool names with other characters; rules use the server's name unchanged. The agent's full name may be at most 64 characters. Naka finds the server by looking the whole name up, never by splitting it at `__`, so tool names with underscores of their own work fine.
