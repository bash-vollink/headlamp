#!/usr/bin/env python3
"""Headlamp example extension: raw JSON-RPC 2.0 over stdio, no SDK.

Protocol in one paragraph: read one JSON object per line from stdin, write one
per line to stdout. Answer requests (they have an "id") with {"id", "result"}
or {"id", "error"}. Send views with the ui/render notification. Everything
else you print goes to stdout and breaks the protocol, so log to stderr.
"""
import json
import sys
import unicodedata

MAX_RESULTS = 50
next_id = 1
results = {}  # item id -> character, for the latest query


def build_index():
    """(name, char) for every named character in the Basic Multilingual Plane and emoji blocks."""
    out = []
    for cp in list(range(0x20, 0x3000)) + list(range(0x1F300, 0x1FAFF)):
        ch = chr(cp)
        name = unicodedata.name(ch, "")
        if name:
            out.append((name, ch))
    return out


INDEX = build_index()


def search(query):
    """Characters whose name contains every word of the query (case-insensitive)."""
    words = query.upper().split()
    if not words:
        return []
    hits = [(n, c) for n, c in INDEX if all(w in n for w in words)]
    # Shorter names first: "ARROW" finds "LEFTWARDS ARROW" before "LONG LEFTWARDS DOUBLE ARROW".
    hits.sort(key=lambda h: len(h[0]))
    return hits[:MAX_RESULTS]


def send(msg):
    msg["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def render(query):
    results.clear()
    items = []
    for name, ch in search(query):
        cp = "U+%04X" % ord(ch)
        results[cp] = ch
        items.append({
            "id": cp,
            "title": name.title(),
            "subtitle": cp,
            "icon": ch,
            "actions": [{"id": "copy", "title": "Copy Character"}],
        })
    send({"method": "ui/render", "params": {"view": {
        "type": "list",
        "filtering": "extension",
        "searchBarPlaceholder": "Character name, e.g. right arrow, snowman, euro",
        "items": items,
        "emptyView": {"title": "Type a character name" if not query.strip() else "No characters found",
                      "description": "Every word must appear in the Unicode name"},
    }}})


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method, params, rid = msg.get("method"), msg.get("params") or {}, msg.get("id")
    if method == "initialize":
        send({"id": rid, "result": {}})
    elif method == "command/run":
        render("")
        send({"id": rid, "result": {}})
    elif method == "query/changed":
        render(params.get("query", ""))
    elif method == "action/run":
        ch = results.get(params.get("itemId"))
        if params.get("actionId") == "copy" and ch is not None:
            # Our own request to the host; its response arrives later on stdin
            # (a message without "method"), which this loop simply ignores.
            send({"id": next_id, "method": "clipboard/copy", "params": {"text": ch}})
            next_id += 1
            send({"method": "ui/toast", "params": {"style": "success", "title": "Copied " + ch}})
            send({"method": "panel/close", "params": {}})
            send({"id": rid, "result": {}})
        else:
            send({"id": rid, "error": {"code": -32004, "message": "nothing to copy"}})
    elif method == "shutdown":
        break
    elif rid is not None and method is not None:
        send({"id": rid, "error": {"code": -32601, "message": "unknown method"}})
