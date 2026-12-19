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

Tool names are the server's own names for now. Once Naka fronts several servers, rules will name tools by server ID and original name ([ADR 0006](../decisions/0006-tool-naming.md)); this page will change with that code.
