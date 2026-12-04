"""Minimal Headlamp extension helper for Python 3.8+ (optional; stdlib only).

Copy this file next to your main.py. It speaks newline-delimited JSON-RPC 2.0
on stdin/stdout. Never print() to stdout yourself: use ctx.log() (stderr).

    from headlamp import Extension
    ext = Extension()

    @ext.command("hello")
    def hello(ctx, args):
        ctx.render({"type": "list", "items": [
            {"id": "a", "title": "Hi", "actions": [{"id": "copy", "title": "Copy"}]}]})

    @ext.on_action
    def action(ctx, ev):            # ev: {"actionId", "itemId"?, "formValues"?}
        if ev["actionId"] == "copy":
            ctx.copy("Hi")

    ext.run()

Raise HeadlampError(code, message) from a handler to return a JSON-RPC error
(the host shows it as a failure toast). Docs: docs/extensions/.
"""

import json
import sys
import traceback


class HeadlampError(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code
        self.message = message


class Context:
    def __init__(self, ext):
        self._ext = ext
        self.preferences = {}
        self.support_path = ""

    # UI (notifications)
    def render(self, view):
        self._ext._notify("ui/render", {"view": view})

    def push(self, view):
        self._ext._notify("ui/push", {"view": view})

    def pop(self):
        self._ext._notify("ui/pop", {})

    def toast(self, title, style="info", message=None):
        p = {"title": title, "style": style}
        if message is not None:
            p["message"] = message
        self._ext._notify("ui/toast", p)

    def close_panel(self):
        self._ext._notify("panel/close", {})

    # Effects (requests; they block until the host answers)
    def copy(self, text, concealed=False, clear_after_ms=None):
        p = {"text": text, "concealed": concealed}
        if clear_after_ms:
            p["clearAfterMs"] = clear_after_ms
        return self._ext._request("clipboard/copy", p)

    def paste(self, text, concealed=False, clear_after_ms=None):
        p = {"text": text, "concealed": concealed}
        if clear_after_ms:
            p["clearAfterMs"] = clear_after_ms
        return self._ext._request("clipboard/paste", p)

    def open(self, target, application=None, background=False):
        p = {"target": target}
        if application:
            p["application"] = application
        if background:
            p["background"] = True
        return self._ext._request("open", p)

    def storage_get(self, key):
        return self._ext._request("storage/get", {"key": key})["value"]

    def storage_set(self, key, value):
        self._ext._request("storage/set", {"key": key, "value": value})

    def storage_delete(self, key):
        self._ext._request("storage/delete", {"key": key})

    def secret_get(self, key):
        return self._ext._request("secrets/get", {"key": key})["value"]

    def secret_set(self, key, value):
        self._ext._request("secrets/set", {"key": key, "value": value})

    def secret_delete(self, key):
        self._ext._request("secrets/delete", {"key": key})

    def log(self, *args):
        print(*args, file=sys.stderr, flush=True)


class Extension:
    def __init__(self):
        self._commands = {}
        self._on_action = None
        self._on_query = None
        self._on_popped = None
        self._on_closed = None
        self._on_init = None
        self._next_id = 1
        self._queue = []  # messages read while waiting for a response
        self.ctx = Context(self)

    # decorators
    def command(self, command_id):
        def deco(fn):
            self._commands[command_id] = fn
            return fn
        return deco

    def on_action(self, fn):
        self._on_action = fn
        return fn

    def on_query(self, fn):
        self._on_query = fn
        return fn

    def on_view_popped(self, fn):
        self._on_popped = fn
        return fn

    def on_view_closed(self, fn):
        """Every view of the open command is gone (panel hidden, Esc on the root
        view, or another command took the panel). Stop timers, drop view data."""
        self._on_closed = fn
        return fn

    def on_initialize(self, fn):
        self._on_init = fn
        return fn

    # wire
    def _send(self, msg):
        msg["jsonrpc"] = "2.0"
        sys.stdout.write(json.dumps(msg) + "\n")
        sys.stdout.flush()

    def _notify(self, method, params):
        self._send({"method": method, "params": params})

    def _read(self):
        line = sys.stdin.readline()
        if not line:
            sys.exit(0)
        line = line.strip()
        if not line:
            return None
        try:
            return json.loads(line)
        except ValueError:
            self.ctx.log("headlamp.py: invalid JSON from host")
            return None

    def _request(self, method, params):
        rid = self._next_id
        self._next_id += 1
        self._send({"id": rid, "method": method, "params": params})
        while True:
            msg = self._read()
            if msg is None:
                continue
            if "method" not in msg and msg.get("id") == rid:
                if "error" in msg:
                    raise HeadlampError(msg["error"]["code"], msg["error"]["message"])
                return msg.get("result")
            self._queue.append(msg)

    def _reply(self, rid, fn):
        try:
            fn()
            self._send({"id": rid, "result": {}})
        except HeadlampError as e:
            self._send({"id": rid, "error": {"code": e.code, "message": e.message}})
        except Exception as e:  # noqa: BLE001
            traceback.print_exc(file=sys.stderr)
            self._send({"id": rid, "error": {"code": -32004, "message": str(e)}})

    def _handle(self, msg):
        method = msg.get("method")
        if method is None:
            return  # stray response
        p = msg.get("params") or {}
        rid = msg.get("id")
        if method == "initialize":
            self.ctx.preferences = p.get("preferences", {})
            self.ctx.support_path = p.get("supportPath", "")
            self._reply(rid, lambda: self._on_init and self._on_init(self.ctx))
        elif method == "command/run":
            fn = self._commands.get(p.get("command"))
            if fn is None:
                self._send({"id": rid, "error": {"code": -32601, "message": "unknown command %s" % p.get("command")}})
            else:
                self._reply(rid, lambda: fn(self.ctx, p.get("arguments", {})))
        elif method == "action/run":
            if self._on_action is None:
                self._send({"id": rid, "error": {"code": -32601, "message": "no action handler"}})
            else:
                self._reply(rid, lambda: self._on_action(self.ctx, p))
        elif method == "query/changed":
            if self._on_query:
                try:
                    self._on_query(self.ctx, p.get("query", ""), p.get("viewId"))
                except Exception:  # noqa: BLE001
                    traceback.print_exc(file=sys.stderr)
        elif method == "view/popped":
            if self._on_popped:
                self._on_popped(self.ctx, p.get("viewId"))
        elif method == "view/closed":
            if self._on_closed:
                self._on_closed(self.ctx)
        elif method == "shutdown":
            sys.exit(0)
        elif method == "cancel":
            pass  # synchronous helper: nothing in flight to cancel
        elif rid is not None:
            self._send({"id": rid, "error": {"code": -32601, "message": "unknown method %s" % method}})

    def run(self):
        while True:
            msg = self._queue.pop(0) if self._queue else self._read()
            if msg is not None:
                self._handle(msg)
