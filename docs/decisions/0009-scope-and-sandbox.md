# 0009. What Naka is, an optional sandbox per server, and what to build next

- **Status:** Accepted
- **Date:** 2026-12-21
- **Deciders:** Roshan (accepted 2026-12-25; Roshan decides Naka on his own from this date)

## Context

Naka works today in front of one MCP server: it checks each tool call against `naka.toml`, refuses what isn't allowed, and records everything for the replay page. Before building more, we need to say clearly what Naka is, and in what order the next pieces come.

Two things came up while comparing Naka with similar tools:

- **Few tools let a person approve a risky call.** Today a `needs_approval` tool is simply refused. Letting a person say yes or no, and recording who decided, is what sets Naka apart, together with a replay that shows which rule decided each call.
- **Rules only see what a call asks for.** Naka can check that `read_text_file` asks for a file inside `~/Documents/Workspace`. It can't stop a buggy or hostile MCP server from doing more than it was asked once the call reaches it, such as reading other files or sending data over the network. Only running the server inside a box (a container) can limit that.

## Decision

1. **What Naka is.** A checkpoint, an approval step and a replay recorder for MCP tool calls. Every rule lives in `naka.toml`.

2. **An optional sandbox for each server, built into Naka.** In `naka.toml`, each server can say which box to run in, and which folders and network it may use. Naka writes the container command itself, so nobody has to write `docker run` commands by hand. An illustration of the shape only; the key names are **not final** and nothing reads them yet:

   ```toml
   # Illustration only: planned shape, not a working config yet.
   [servers.files]
   command = "npx"
   args = ["-y", "@modelcontextprotocol/server-filesystem", "/workspace"]
   sandbox = "docker"                         # or "gvisor"; leave out for no box
   sandbox_folders = ["~/Documents/Workspace"]  # the only folders the server can see
   sandbox_network = "none"                   # no internet unless you allow it
   ```

3. **Docker first, gVisor later.** Docker is what most people already have, including on Mac and Windows through Docker Desktop. gVisor is a stronger box that runs under Docker, but only on Linux, so it comes second.

4. **Off by default, with a warning.** A server with no `sandbox` line runs as it does today, directly on the machine. At start-up, Naka prints one warning for each such server, for example:

   ```text
   Server [files] runs without a sandbox: it can reach everything your user account can.
   ```

5. **The replay page shows the box.** The log records whether each call ran inside a box, and which one. Cards can then tell apart "blocked by rule" (Naka refused it before the server saw it) and "blocked by box" (the call reached the server, but the box stopped what it tried). Naka can't see inside the box, so how reliably it can tell a box block from an ordinary server error is still to be worked out.

6. **No container runtime of our own.** Docker and gVisor already do this well. Writing our own, or using microVMs like Firecracker, is a large job, and Firecracker needs Linux with KVM, so it wouldn't run on a Mac.

7. **Order of work:** several servers behind one Naka (finishing milestone 1), then approvals, then the sandbox, then WASM rule plugins. [ADR 0002](0002-policy-rules-as-wasm-plugins.md) on plugins stays open with Nikhil.

## Options considered

| Option | For | Against |
| --- | --- | --- |
| **Sandbox built into Naka, optional per server (chosen)** | One config file for rules and boxes; replay can show which box each call used; no hand-written `docker run` commands | More for Naka to do; needs Docker installed to use it |
| Leave boxing to users (docs only) | Nothing to build | Easy to get wrong; replay can't know which server was boxed |
| Our own runtime or microVMs (Firecracker) | Full control; very strong isolation | Huge job for two people; Firecracker needs Linux KVM, so no Mac |
| Sandbox on by default | Safer out of the box | Breaks the five-minute quick start for anyone without Docker |
| Sandbox before approvals | Protects against bad servers sooner | Approvals are what sets Naka apart and what users ask for first |

## Consequences

- Approvals come next after several servers: a `needs_approval` call will wait for a person instead of being refused. How the person answers (the replay page, the terminal, or Slack later) is still to decide.
- Using the sandbox needs Docker. On a Mac, Docker runs inside a small virtual machine, so boxed servers start slower and file access is slower.
- The config reference, security model and replay page change when the sandbox code lands.
- The roadmap now lists approvals in milestone 2 and the sandbox in milestone 3, before WASM plugins. With both added, the first version will likely take longer than the original eight weeks.

## Links

- [Roadmap](../roadmap.md)
- [Security model](../architecture/security-model.md)
- [ADR 0002: WASM rule plugins](0002-policy-rules-as-wasm-plugins.md)
- [ADR 0008: self-hosted only](0008-self-hosted-only.md)
- Docker: https://docs.docker.com/
- gVisor: https://gvisor.dev/
- Firecracker (needs KVM): https://firecracker-microvm.github.io/
