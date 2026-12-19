# Config reference

> Status: Current · Last updated: 2026-12-19

Every key Naka reads from its config file today. The file is TOML ([ADR 0007](../decisions/0007-config-format.md)), and its path is the first argument to `naka`:

```text
naka <config file> <server command> [server args...]
```

Start from [`naka.example.toml`](../../naka.example.toml) at the top of the repo.

## Checks at start-up

Naka reads and checks the whole file before it starts the server. It refuses to start, with a message naming the problem, when:

- the file can't be read
- it isn't valid TOML
- it has a key not listed on this page, such as a typo (`alowed_tools`)
- a required key is missing
- two `[[agents]]` blocks have the same `agent` name
- a path rule is empty, has an `allow_under` folder that doesn't start with `/` or `~/`, or covers a tool that isn't in `allowed_tools`

## `[[agents]]`

**Required.** One block per agent, listing the tools it may call. Calls are denied by default: any tool not listed in `allowed_tools` or `needs_approval` is refused.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent` | string | Yes | The agent's name. Until agents get their own identity (milestone 2), Naka checks every call as `claude`, so you need a block with this name. |
| `allowed_tools` | list of strings | Yes | Tools the agent may call. Names as the upstream server reports them, such as `list_directory`. |
| `needs_approval` | list of strings | No (default empty) | Tools that need a person's OK. There is no way to approve yet, so Naka refuses these with a "holding this call" message. |

Example:

```toml
[[agents]]
agent = "claude"
allowed_tools = ["list_directory", "list_allowed_directories"]
needs_approval = ["write_file", "edit_file"]
```

### `[[agents.path_rules]]`

**Optional.** Extra checks on the file paths inside calls to allowed tools. Each block belongs to the `[[agents]]` block written just above it. When a call matches several path rules, it must pass all of them.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `tools` | list of strings | Yes | Tools this rule covers. Each must also be in the agent's `allowed_tools`. |
| `arguments` | list of strings | Yes | Names of the arguments that hold paths, such as `path`. Each may be one string or a list of strings. A call missing one of them is refused. |
| `allow_under` | list of strings | Yes | Folders every path must be inside. Start each with `/` or `~/` (your home folder). |
| `deny_names` | list of strings | No (default empty) | Names no part of the path may have. `*` matches any run of characters, so `*.pem` matches `server.pem`. Case is ignored. A folder name such as `.ssh` blocks everything inside it. |

Before comparing, Naka expands `~/`, removes `.` and `..`, and follows links, so `~/Documents/Workspace/../../.ssh/id_rsa` and a link that points outside the folder are both caught. Relative paths are refused.

Example:

```toml
[[agents.path_rules]]
tools = ["list_directory", "read_text_file"]
arguments = ["path"]
allow_under = ["~/Documents/Workspace"]
deny_names = [".env", ".env.*", "*.pem", "*.key", ".ssh", ".aws"]
```

## Tool names

Tool names are the server's own names for now. Once Naka fronts several servers, rules will name tools by server ID and original name ([ADR 0006](../decisions/0006-tool-naming.md)); this page will change with that code.
