#!/usr/bin/env python3
"""A tiny OpenAI-compatible server for trying Headlamp's AI chat without a real key.

    python3 scripts/mock-openai.py [port]      # default 8787

Then add a provider in Headlamp ("Manage AI Providers"):
    Base URL: http://127.0.0.1:8787/v1    API key: anything except "bad"
Models: mock-fast (streams), mock-plain (one JSON reply). Model "missing" gives a 404.
"""
import json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8787
REPLY = ("Here's a mock answer to **{q}**.\n\n```python\nprint('hello from the mock server')\n```\n\n"
         "- streamed in small pieces\n- from a local server, no real API involved\n")


class Handler(BaseHTTPRequestHandler):
    def _json(self, status, obj):
        body = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _authorized(self):
        if self.headers.get("Authorization", "") == "Bearer bad":
            self._json(401, {"error": {"message": "Invalid API key"}})
            return False
        return True

    def do_GET(self):
        if not self._authorized():
            return
        if self.path.rstrip("/") == "/v1/models":
            self._json(200, {"object": "list", "data": [{"id": "mock-fast"}, {"id": "mock-plain"}]})
        else:
            self._json(404, {"error": {"message": "not found"}})

    def do_POST(self):
        if not self._authorized():
            return
        if self.path.rstrip("/") != "/v1/chat/completions":
            return self._json(404, {"error": {"message": "not found"}})
        req = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        model = req.get("model", "")
        if model == "missing":
            return self._json(404, {"error": {"message": f"The model `{model}` does not exist"}})
        q = next((m["content"] for m in reversed(req.get("messages", [])) if m.get("role") == "user"), "")
        text = REPLY.format(q=q[:80])
        if model == "mock-plain" or not req.get("stream"):
            return self._json(200, {"choices": [{"message": {"role": "assistant", "content": text}}]})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for i in range(0, len(text), 6):
            chunk = {"choices": [{"delta": {"content": text[i:i + 6]}}]}
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
            self.wfile.flush()
            time.sleep(0.03)
        self.wfile.write(b"data: [DONE]\n\n")

    def log_message(self, fmt, *args):
        sys.stderr.write("mock-openai: " + fmt % args + "\n")


print(f"mock OpenAI-compatible server on http://127.0.0.1:{PORT}/v1", file=sys.stderr)
ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
