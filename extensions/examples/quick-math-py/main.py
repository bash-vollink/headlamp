#!/usr/bin/env python3
"""Headlamp example extension: raw JSON-RPC 2.0 over stdio, no SDK.

Protocol in one paragraph: read one JSON object per line from stdin, write one
per line to stdout. Answer requests (they have an "id") with {"id", "result"}
or {"id", "error"}. Send views with the ui/render notification. Everything
else you print goes to stdout and breaks the protocol, so log to stderr.
"""
import ast
import json
import math
import operator
import sys

OPS = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
       ast.Div: operator.truediv, ast.Pow: operator.pow, ast.Mod: operator.mod,
       ast.FloorDiv: operator.floordiv, ast.USub: operator.neg, ast.UAdd: operator.pos}
NAMES = {"pi": math.pi, "e": math.e}
FUNCS = {"sqrt": math.sqrt, "sin": math.sin, "cos": math.cos, "tan": math.tan,
         "log": math.log, "abs": abs, "round": round}

last_result = None
next_id = 1


def evaluate(expr):
    """Safely evaluate arithmetic (no names except a few math constants/functions)."""
    def ev(n):
        if isinstance(n, ast.Expression):
            return ev(n.body)
        if isinstance(n, ast.Constant) and isinstance(n.value, (int, float)):
            return n.value
        if isinstance(n, ast.BinOp) and type(n.op) in OPS:
            return OPS[type(n.op)](ev(n.left), ev(n.right))
        if isinstance(n, ast.UnaryOp) and type(n.op) in OPS:
            return OPS[type(n.op)](ev(n.operand))
        if isinstance(n, ast.Name) and n.id in NAMES:
            return NAMES[n.id]
        if isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id in FUNCS:
            return FUNCS[n.func.id](*[ev(a) for a in n.args])
        raise ValueError("unsupported")
    expr = expr.replace("^", "**").replace("×", "*").replace("÷", "/")
    value = ev(ast.parse(expr, mode="eval"))
    if isinstance(value, float) and value.is_integer() and abs(value) < 1e15:
        value = int(value)
    return value


def send(msg):
    msg["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def render(query):
    global last_result
    items = []
    if query.strip():
        try:
            last_result = str(evaluate(query))
            items.append({
                "id": "result",
                "title": last_result,
                "subtitle": "= " + query.strip(),
                "icon": "🧮",
                "accessories": [{"text": "Enter to copy"}],
                "actions": [{"id": "copy", "title": "Copy Result"}],
            })
        except Exception:
            last_result = None
    send({"method": "ui/render", "params": {"view": {
        "type": "list",
        "filtering": "extension",
        "searchBarPlaceholder": "Type an expression, e.g. 2^10 / 4",
        "items": items,
        "emptyView": {"title": "Type an expression" if not query.strip() else "Not a valid expression",
                      "description": "+ - * / ^ % and sqrt, sin, cos, log, pi, e"},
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
        if params.get("actionId") == "copy" and last_result is not None:
            # Our own request to the host; its response arrives later on stdin
            # (a message without "method"), which this loop simply ignores.
            send({"id": next_id, "method": "clipboard/copy", "params": {"text": last_result}})
            next_id += 1
            send({"method": "ui/toast", "params": {"style": "success", "title": "Copied " + last_result}})
            send({"method": "panel/close", "params": {}})
            send({"id": rid, "result": {}})
        else:
            send({"id": rid, "error": {"code": -32004, "message": "nothing to copy"}})
    elif method == "shutdown":
        break
    elif rid is not None and method is not None:
        send({"id": rid, "error": {"code": -32601, "message": "unknown method"}})
