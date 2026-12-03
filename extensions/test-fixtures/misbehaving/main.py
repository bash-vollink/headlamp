import json, sys, time

def send(m):
    m["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()

for line in sys.stdin:
    m = json.loads(line)
    method, rid, p = m.get("method"), m.get("id"), m.get("params") or {}
    if method == "initialize":
        send({"id": rid, "result": {}})
    elif method == "command/run":
        c = p["command"]
        if c == "bad-view":
            send({"method": "ui/render", "params": {"view": {"type": "list", "items": [{"id": "a", "titel": "typo"}]}}})
            send({"id": rid, "result": {}})
        elif c == "no-capability":
            send({"id": 99, "method": "clipboard/copy", "params": {"text": "x"}})
            send({"id": rid, "result": {}})
        elif c == "garbage":
            sys.stdout.write("this is not json\n"); sys.stdout.flush()
            send({"id": rid, "result": {}})
        elif c == "hang":
            pass  # never answer: the host times out after 10 s
        elif c == "crash":
            print("about to crash", file=sys.stderr, flush=True)
            sys.exit(3)
    elif method == "shutdown":
        break
