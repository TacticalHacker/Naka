# Config reference

> Status: Current · Last updated: 2026-12-25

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
- `[naka] agent` names no `[[agents]]` block, `approval_timeout_minutes` is outside 1 to 1440, or `log_file` is empty
- a rule names a tool without its server (`read_text_file` instead of `files/read_text_file`), or on a server that has no `[servers.<id>]` table
- a server has `sandbox_` keys but no `sandbox` line, or `sandbox` without `sandbox_image`, or a sandbox folder that doesn't start with `/` or `~/`
- a path rule is empty, has an `allow_under` folder that isn't a full path (`/work`, or `C:\work` on Windows) and doesn't start with `~/`, or covers a tool that isn't in `allowed_tools`

Then it starts each server, in server ID order, and asks for its tools. It refuses to start if a server can't be started, doesn't finish its start-up within 2 minutes, or if two tools would get the same name (see [Tool names](#tool-names)).

## `[naka]`

**Optional.** Naka's own settings. Every key has a default, so you can leave the table out.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `agent` | string | `"claude"` | Over stdio (`naka naka.toml`), the `[[agents]]` block every call is checked against. There must be a block with this name. `naka serve` ignores it: each agent signs in with its own key. |
| `log_file` | string | `/tmp/naka.log` (`naka.log` in the temp folder on Windows) | Where every message is logged. A leading `~/` means your home folder. `naka replay naka.toml` opens this file. |
| `approval_timeout_minutes` | whole number, 1 to 1440 | `10` | How long a held call waits for your OK before Naka refuses it. |
| `listen` | `address:port` | `"127.0.0.1:8787"` | Where `naka serve` listens. Keep `127.0.0.1` unless agents on other computers need it, and then put Naka behind an HTTPS proxy: Naka itself speaks plain HTTP. |

```toml
[naka]
agent = "claude"
log_file = "~/naka-logs/naka.log"
approval_timeout_minutes = 5
```

## `[servers.<id>]`

**Required, at least one.** The MCP servers Naka starts and sits in front of, one table each. `<id>` is your name for the server, its **server ID**: 1 to 20 lowercase letters, digits and hyphens, such as `files` or `jira-cloud`. Rules and the replay page refer to the server by it.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `command` | string | Yes | The program to run, such as `pnpm`. On Windows, a name with no extension is also looked for with each extension in `PATHEXT`, so `pnpm` finds `pnpm.cmd`. |
| `args` | list of strings | No (default empty) | Its arguments. A leading `~/` (or a lone `~`) is turned into your home folder, since Naka runs the program directly, without a shell to do it. The home folder is `HOME`, or `USERPROFILE` on Windows, where `~\` works too. |
| `sandbox` | string | No | `"docker"` runs the server inside a Docker container. `"gvisor"` does the same with gVisor's `runsc` runtime, a stronger box (Linux only; install `runsc` and register it with Docker first). Leave it out to run the server straight on your computer. See [Sandbox](#sandbox). |
| `sandbox_image` | string | With `sandbox` | The Docker image that has the server installed. |
| `sandbox_folders` | list of strings | No (default empty) | The only folders the boxed server can see. Start each with `/` or `~/`. Not on Windows yet. |
| `sandbox_network` | string | No (default `"none"`) | `"none"`: no network at all. `"bridge"`: Docker's usual network, with internet access. |

Each server runs as Naka's child program, with Naka's environment, and stops when Naka stops. At every start, Naka prints a warning for each server without a sandbox: it can reach everything your user account can.

Example:

```toml
[servers.files]
command = "pnpm"
args = ["dlx", "@modelcontextprotocol/server-filesystem", "~/Documents"]

[servers.memory]
command = "pnpm"
args = ["dlx", "@modelcontextprotocol/server-memory"]
```

### `env` and secrets

`env` sets environment variables for one server. A value of `secret:<name>` is filled in from the `[secrets]` table, so the token lives in Naka's environment and never in `naka.toml`, the agent's config or its prompt:

```toml
[secrets]
github = { env = "GITHUB_TOKEN" }   # Naka reads $GITHUB_TOKEN at start-up

[servers.github]
command = "github-mcp-server"
args = ["stdio"]
env = { GITHUB_PERSONAL_ACCESS_TOKEN = "secret:github", GITHUB_READ_ONLY = "1" }
```

| Key | Where | Meaning |
| --- | --- | --- |
| `[secrets] <name> = { env = "VAR" }` | top level | A secret called `<name>`, read from the environment variable `VAR` when Naka starts. Naka refuses to start if `VAR` isn't set. |
| `env` | `[servers.<id>]` | Variables for this server. Plain values are passed as written. |

- A server gets only the secrets its own `env` names. The variables secrets come from (`GITHUB_TOKEN` above) are taken out of every server's environment, so one server can't read another's token.
- In a sandbox, Naka passes them with `docker run -e NAME`, so values never appear on the command line.
- Wherever a secret's value appears in the log, or in an answer going to the agent, Naka writes `[secret:<name>]` instead. Values shorter than 4 characters aren't masked.

### Sandbox

A buggy or hostile server can do more than a call asks for, such as reading other files or sending data out. A sandbox limits what the server itself can reach ([ADR 0009](../decisions/0009-scope-and-sandbox.md)). It needs Docker, and is off unless you add the `sandbox` line.

With `sandbox = "docker"`, Naka doesn't start `command` directly. It starts it inside a container from `sandbox_image`, with:

- only the `sandbox_folders` visible, each at the same path as on your computer, so paths in tool calls mean the same on both sides
- no network, unless `sandbox_network = "bridge"`
- no special Linux powers (`--cap-drop ALL`, `no-new-privileges`)

The container is named `naka-<run>-<server ID>` and removed when Naka stops. Naka's start-up line shows the full `docker run` command.

The image must already contain the server, because the box has no network to download it. [`examples/sandbox/filesystem.Dockerfile`](../../examples/sandbox/filesystem.Dockerfile) builds one for the file server:

```bash
docker build -t naka-files -f examples/sandbox/filesystem.Dockerfile .
```

```toml
[servers.files]
command = "mcp-server-filesystem"
args = ["~/Documents/Workspace"]
sandbox = "docker"
sandbox_image = "naka-files"
sandbox_folders = ["~/Documents/Workspace"]
```

A boxed server starts a little slower, more so on a Mac, where Docker runs in a small virtual machine. The image's user may not be allowed to write to your folders on Linux, since files keep their owner's user number.

## `[[agents]]`

**Required.** One block per agent, listing the tools it may call. Calls are denied by default: any tool not listed in `allowed_tools` or `needs_approval` is refused, and left out of the tool list the agent sees.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent` | string | Yes | The agent's name. Over stdio, Naka checks every call as the agent named in `[naka] agent` (`claude` by default), so you need a block with that name. Over HTTP, the key decides. |
| `allowed_tools` | list of strings | Yes | Tools the agent may call, each as `<server ID>/<tool>`, such as `files/list_directory`. |
| `needs_approval` | list of strings | No (default empty) | Tools that need a person's OK, named the same way. See [Approvals](#approvals). |
| `key_env` | string | Only for `naka serve` | The name of an environment variable holding this agent's key, at least 16 characters. The key itself never goes in `naka.toml`. `naka serve` refuses to start if the variable isn't set. |

Example:

```toml
[[agents]]
agent = "claude"
allowed_tools = ["files/list_directory", "files/list_allowed_directories", "memory/read_graph"]
needs_approval = ["files/write_file", "memory/create_entities"]
```

### Approvals

When the agent calls a tool on its `needs_approval` list, Naka holds the call and asks you in the agent's app, using MCP's built-in way for a server to ask the user a question (called *elicitation*). Claude Code shows it as a small form with the agent, the tool, the server, the arguments and the rule. The call runs only if you tick **Allow this call** and accept. It is refused if you decline, close the question, accept without ticking the box, or nobody answers within `[naka] approval_timeout_minutes` (10 by default). The agent then gets a "Naka did not run this call" message saying why.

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

### `[[agents.rate_limits]]`

Caps how often the agent may call some tools. Optional; an agent can have several.

```toml
[[agents.rate_limits]]
tools = ["files/write_file", "files/move_file"]   # or ["*"] for every tool
calls = 20
per_minutes = 60
```

| Key | Type | Meaning |
| --- | --- | --- |
| `tools` | list of `server/tool`, or `"*"` | Which tools this limit counts. Each listed tool counts toward the same total. |
| `calls` | number, 1 or more | How many calls the window allows |
| `per_minutes` | number, 1 to 1440 | How long the window is. It slides: a call stops counting `per_minutes` after it ran. |

A call over a limit is denied before it reaches the server, and the replay page names the limit (`agent "claude" › rate_limits #1`). Only calls that run are counted: denied calls aren't. A held call over its limit is refused without asking you. Counts start again from zero each time Naka starts.

## `[[plugins]]`

**Optional.** Rule plugins: your own checks, compiled to WebAssembly, run on every matching call that the `[[agents]]` rules let through. A plugin can deny a call or hold it for your OK, never allow one the rules refuse. The interface is in [plugin-interface.md](../architecture/plugin-interface.md).

```toml
[[plugins]]
name = "company-mail"
file = "plugins/company-mail/target/wasm32-unknown-unknown/release/company_mail.wasm"
tools = ["mail/send_email"]          # or ["*"] for every call
config = { domains = "example.com" }  # text settings handed to the plugin
```

| Key | Type | Meaning |
| --- | --- | --- |
| `name` | string | Shown as the rule that decided (`plugin "company-mail"`). Each plugin needs its own. |
| `file` | path | The `.wasm` file. `~/` means your home folder. Naka refuses to start if it's missing or won't load. |
| `tools` | list of `server/tool`, or `"*"` | Which calls the plugin sees |
| `config` | table of text values | Settings the plugin reads, such as allowed mail domains |

Plugins run in order; the first deny wins. Each call gets 100 ms and 16 MiB, with no files, network or environment. A crash, a time-out or an answer Naka can't read denies the call.

To build the example plugin: `rustup target add wasm32-unknown-unknown`, then `cargo build --release --target wasm32-unknown-unknown --manifest-path plugins/company-mail/Cargo.toml`.

## Over HTTP: `naka serve`

`naka serve naka.toml` starts the same servers, with the same checks, but agents connect over HTTP (MCP's Streamable HTTP transport) at `http://<listen>/mcp` instead of starting Naka themselves. Several agents can connect at once, each with its own key, and each sees only its own tools:

```bash
export NAKA_KEY_CLAUDE="$(openssl rand -hex 24)"
naka serve naka.toml
claude mcp add --transport http naka http://127.0.0.1:8787/mcp --header "Authorization: Bearer $NAKA_KEY_CLAUDE"
```

- Every request needs `Authorization: Bearer <key>`. A missing or wrong key gets `401`.
- `initialize` opens a session (the `Mcp-Session-Id` header). Only the agent that opened a session can use it.
- A request from a web page (an `Origin` header that isn't this computer) gets `403`, so a site you visit can't reach your Naka.
- Rate limits count per agent, across all of its sessions.
- Ctrl-C stops Naka and its servers.

## Tool names

Two servers can have tools with the same name, so each tool has two names ([ADR 0006](../decisions/0006-tool-naming.md)):

| Where | Form | Example |
| --- | --- | --- |
| What the agent sees and calls | `<server ID>__<tool>` (two underscores) | `files__read_text_file` |
| What you write in `naka.toml` rules | `<server ID>/<tool>` | `files/read_text_file` |

The tool part is the server's own name for it. In what the agent sees, any character other than letters, digits, `_` and `-` becomes `_`, because AI models refuse tool names with other characters; rules use the server's name unchanged. The agent's full name may be at most 64 characters. Naka finds the server by looking the whole name up, never by splitting it at `__`, so tool names with underscores of their own work fine.
