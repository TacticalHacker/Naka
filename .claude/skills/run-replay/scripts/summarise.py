#!/usr/bin/env python3
"""Summarise what the running replay page shows, from its /api/replay JSON.

Prints each run in the log, newest first: when it started, the agent app,
the agent name, the servers, and each tool call with what Naka did. It never
prints call arguments, results or message bodies, because the log holds full
messages, file contents included.

Usage: python3 .claude/skills/run-replay/scripts/summarise.py [base url]
       The base url defaults to http://127.0.0.1:7878.
"""

import json
import sys
import urllib.request
from collections import Counter
from datetime import datetime

MAX_RUNS = 5  # older runs are only counted, to keep the summary short
MAX_CALLS = 15  # per run
MAX_TEXT = 100  # reasons and server errors are cut to this many characters


def clock(ms, fmt="%H:%M:%S"):
    return datetime.fromtimestamp(ms / 1000).strftime(fmt) if ms else "?"


def short(text):
    text = " ".join(str(text).split())
    return text if len(text) <= MAX_TEXT else text[: MAX_TEXT - 1] + "…"


def plural(n, word):
    return f"{n} {word}" if n == 1 else f"{n} {word}s"


def started_at(session):
    events = session.get("events") or []
    return events[0].get("at_ms", 0) if events else 0


def describe_servers(session):
    servers = session.get("servers") or []
    if servers:
        return ", ".join(f"{s.get('id', '?')} ({s.get('tools', 0)} tools)" for s in servers)
    # Logs from before several servers were supported name one server command.
    return session.get("server_command") or session.get("server") or "not recorded"


def print_run(session):
    events = session.get("events") or []
    calls = [e for e in events if e.get("kind") == "call"]
    others = len(events) - len(calls)
    print()
    print(
        f"run started {clock(started_at(session), '%Y-%m-%d %H:%M:%S')}"
        f" · app: {session.get('client') or 'not recorded'}"
        f" · agent: {session.get('agent') or 'not recorded'}"
    )
    if session.get("config"):
        print(f"  config: {session['config']}")
    print(f"  servers: {describe_servers(session)}")

    if not calls:
        print(f"  no tool calls ({plural(others, 'other message')}): the page looks empty"
              " until \"Show other messages\" is ticked")
        return

    counts = Counter(c.get("status", "?") for c in calls)
    breakdown = ", ".join(f"{n} {status}" for status, n in counts.most_common())
    print(f"  tool calls: {len(calls)} ({breakdown}) · {plural(others, 'other message')}")

    # Calls Naka stopped, or the server refused, matter most, so they are always
    # listed. The room left goes to the latest plain allowed calls.
    notable = [i for i, c in enumerate(calls) if c.get("status") != "allowed" or c.get("server_error")]
    notable_set = set(notable)
    plain = [i for i in range(len(calls)) if i not in notable_set]
    room = max(MAX_CALLS - len(notable), 0)
    shown = sorted(notable[:MAX_CALLS] + (plain[-room:] if room else []))
    for call in (calls[i] for i in shown):
        line = f"    {clock(call.get('at_ms'))}  {call.get('status', '?'):<8} "
        if call.get("server"):
            line += f"{call['server']} › "
        line += call.get("tool", "?")
        if call.get("reason"):
            line += f" — {short(call['reason'])}"
        if call.get("rule"):
            line += f" (rule: {short(call['rule'])})"
        if call.get("server_error"):
            line += f" — server refused: {short(call['server_error'])}"
        print(line)
    if len(calls) > len(shown):
        print(f"    …and {len(calls) - len(shown)} more, see the page")


def main():
    base = (sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:7878").rstrip("/")
    try:
        with urllib.request.urlopen(f"{base}/api/replay", timeout=5) as response:
            data = json.load(response)
    except (OSError, ValueError) as error:
        sys.exit(f"Could not read {base}/api/replay ({error}). Is `naka replay` running?")

    found = "found" if data.get("log_found") else "NOT FOUND, so the page shows how to make one"
    print(f"log: {data.get('log_path')} ({found})")
    if data.get("skipped_lines"):
        print(f"skipped lines: {data['skipped_lines']} (lines in the log the page couldn't read)")

    sessions = sorted(data.get("sessions") or [], key=started_at, reverse=True)
    print(f"runs: {len(sessions)}")
    for session in sessions[:MAX_RUNS]:
        print_run(session)
    if len(sessions) > MAX_RUNS:
        print(f"\n…and {len(sessions) - MAX_RUNS} older runs (pick them from the menu on the page)")


if __name__ == "__main__":
    main()
