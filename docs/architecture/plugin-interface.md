# Rule plugin interface

> Status: Draft · Last updated: 2026-12-25

**Everything on this page is Proposed.** No plugin code exists. It's a starting point for Roshan and Nikhil to agree [ADR 0002](../decisions/0002-policy-rules-as-wasm-plugins.md) (WASM rule plugins, still Proposed), and it answers that record's open questions with a suggestion each.

## What a plugin is for

Rules in `naka.toml` say *which* tools an agent may call, and path rules limit file tools to some folders. A plugin will decide based on *what's in the call*: "no deletes outside 9 AM to 6 PM", "mail only to company addresses", "hold any SQL that starts with DROP". Anyone writes one in a language that compiles to WebAssembly (Rust, Go, AssemblyScript, C, and others), and Naka runs it without being rebuilt.

## Where it runs in a call

```
tools/call ─▶ naka.toml rules ─▶ path rules ─▶ plugins, in order ─▶ server
               deny? stop        deny? stop      deny? stop
                                                 needs_approval? ask the person
```

- Plugins run only on calls the `naka.toml` rules already let through (allowed, or held for approval). **A plugin can make a decision stricter, never looser.** It can turn allow into deny or into "ask the person", but it can't allow a tool that `naka.toml` denies.
- The first plugin that denies stops the call. If any plugin asks for approval and none denies, the person is asked once.

## What a plugin sees

One JSON object, the same for every language:

```json
{
  "interface": 1,
  "agent": "claude",
  "server": "files",
  "tool": "write_file",
  "arguments": { "path": "/Users/roshan/notes.md", "content": "..." },
  "time": "2026-12-25T10:15:00+05:30"
}
```

`interface` is the version of this format, so old plugins keep working when we add fields. The plugin never sees secrets, the conversation, or other calls.

## What a plugin answers

```json
{ "decision": "deny", "reason": "deletes are only allowed 9 AM to 6 PM" }
```

`decision` is `allow`, `deny` or `needs_approval`. `reason` is required for the last two; it's shown to the agent, in the approval question and on the replay page, as "decided by plugin [name]".

## Limits (fail closed)

| What goes wrong | What Naka does |
| --- | --- |
| The plugin runs longer than its time limit (suggested: 50 ms) | Deny, reason "plugin [name] took too long" |
| It uses more memory than its limit (suggested: 16 MB) | Deny |
| It crashes, or answers something that isn't valid JSON in this shape | Deny |
| The `.wasm` file is missing or won't load | Naka refuses to start, like a bad `naka.toml` |

Plugins get no files, no network, no environment variables and no clock beyond the `time` field. A plugin that needs a list (company mail domains, say) gets it from its own config, below.

## How it would look in naka.toml (Proposed)

```toml
[[plugins]]
name = "office-hours"
file = "plugins/office_hours.wasm"
tools = ["files/write_file", "files/move_file"]   # which calls it sees
config = { start = "09:00", end = "18:00" }        # passed to the plugin once, at start-up
```

## Suggested answers to ADR 0002's open questions

| Question | Suggestion | Why |
| --- | --- | --- |
| Which runtime? | **Extism** (a plugin framework on Wasmtime) for the first version | Ready-made plugin kits for many languages, and JSON in and out matches the shape above. Raw Wasmtime with the component model is more precise but harder for plugin authors today. Check before deciding: how Extism enforces time and memory limits. |
| Can a plugin change inputs or mask results? | Not in version 1: allow, deny or ask only | Changing data is a bigger promise; it can come in `interface: 2` |
| A built-in simple rule format too? | Not yet | `naka.toml` rules and path rules cover the simple cases; see how people use plugins first |

## First example plugins

1. **office-hours** (Rust): deny write and delete tools outside set hours.
2. **company-mail** (Rust): deny a send-mail tool unless every recipient ends in an allowed domain. This is the prompt-injection demo in [vision.md](../vision.md#use-cases).
3. **sql-guard** (Go or AssemblyScript, to prove another language works): hold `DROP`, `DELETE` without `WHERE`, and `TRUNCATE` for approval.

## Links

- [ADR 0002](../decisions/0002-policy-rules-as-wasm-plugins.md)
- [Security model](security-model.md)
- [Roadmap: milestone 3](../roadmap.md#3-sandbox-and-wasm-rule-plugins-weeks-5-6)
