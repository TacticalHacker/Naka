---
name: run-replay
description: Start, check, open and stop Naka's replay page (`naka replay`, http://127.0.0.1:7878), the local web page that shows every message and tool call that passed through Naka. Use it whenever someone asks to run, open, show, restart or stop the replay page, "the Naka site", the log viewer, or wants to see what an agent did through Naka, even if they don't say "replay".
---

# Run the replay page

`naka replay` serves Naka's only web page: a local viewer for the message log. What the page shows and how to read it is in [docs/contributing.md](../../../docs/contributing.md#see-the-replay-page). This skill is how to start it, prove it works, and stop it again.

The facts the steps rely on live in `crates/naka/src/main.rs`. Check there if anything below looks off, because the log path is due to move into the config later in milestone 1.

| What | Value |
| --- | --- |
| Address | http://127.0.0.1:7878 (`REPLAY_PORT`), this machine only |
| Default log | `/tmp/naka.log`, or `%TEMP%\naka.log` on Windows (`log_path()`). Another log: `cargo run -p naka -- replay <file>` |
| Routes | `/` is the page; `/api/replay` is the JSON it reloads every 2 seconds |

## 1. Look before starting

- **The port.** Run `lsof -nP -iTCP:7878 -sTCP:LISTEN`. If something is already listening, check whether it's a replay page: `curl -s http://127.0.0.1:7878/ | grep -o '<title>[^<]*'` prints `<title>Naka replay` if it is. If so, don't start a second one. Tell the user it was already running (possibly from an older build) and go on to step 3. If it's something else, tell the user what holds the port, and don't stop a process this session didn't start.
- **The log.** Run `ls -la /tmp/naka.log` (on Windows, `dir "%TEMP%\naka.log"`), or the file the user named. A missing log is fine, because the page starts anyway and explains how to make one. Say so up front so an empty page isn't a surprise.

## 2. Build, then start it in the background

Build in the foreground first, so a compile error shows up as a compile error and not as a server that never came up:

```bash
cargo build -p naka
```

Then start it with the Bash tool's `run_in_background`, and keep the task id it returns, because that's how to stop it later:

```bash
cargo run -p naka -- replay          # or: cargo run -p naka -- replay <log file>
```

When it's ready it prints `Naka replay: open http://127.0.0.1:7878 (Ctrl+C to stop)`.

## 3. Prove it works

A process that started is not a page that works. Wait for the port, then hit both routes:

```bash
for i in $(seq 1 30); do curl -s -o /dev/null http://127.0.0.1:7878/ && break; sleep 0.5; done
curl -s -o /dev/null -w 'page: HTTP %{http_code}\n' http://127.0.0.1:7878/    # expect 200
python3 .claude/skills/run-replay/scripts/summarise.py                         # reads /api/replay
```

The script prints each run in the log, newest first: the agent app, the agent name, the servers, and each tool call with what Naka did (allowed, denied, held or invalid), and why. It never prints arguments, results or message bodies.

## 4. Open it and tell the user

On macOS, `open http://127.0.0.1:7878` opens it in the user's browser; on Linux use `xdg-open`. Then tell the user, briefly:

- the address, and that it's running in the background in this session;
- what they'll see, from the summary: how many runs, and the tool calls with what Naka did. If the newest run has no tool calls, say the page will look empty until they tick **Show other messages**, because that run holds only the start-up handshake and tool lists;
- that they can ask you to stop it.

Keep message contents out of the chat. The log holds full messages, file contents included, so tool names, counts and Naka's reasons are enough.

## 5. Stop it

When asked, stop the background task by the id from step 2 (the TaskStop tool), then confirm the port is free: `lsof -nP -iTCP:7878 -sTCP:LISTEN` prints nothing. If the page was started outside this session, don't kill it; tell the user to press Ctrl+C in the terminal running it.

## When something goes wrong

| What you see | What it means |
| --- | --- |
| `naka replay: ... Address already in use` | Something already holds port 7878. Go back to step 1. |
| The summary says `NOT FOUND` | Wrong log path, or Naka hasn't run yet. The page itself explains how to start Naka so it writes a log. |
| `skipped lines: N` | Some lines in the log couldn't be read (an older format, or a line still being written). Mention the count. |
| The page loads but shows no cards | The runs have no tool calls. Say so, and point to **Show other messages**. |
