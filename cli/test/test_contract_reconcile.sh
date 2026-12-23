#!/usr/bin/env bash
set -euo pipefail

sol="$1"
case "$sol" in
  /*) ;;
  *) sol="$(cd "$(dirname "$sol")" && pwd)/$(basename "$sol")" ;;
esac
repo="$(git -C "$PWD" rev-parse --show-toplevel)"
tmp="$(mktemp -d)"
server_pid=""
cleanup() {
  if [ -n "$server_pid" ]; then kill "$server_pid" 2>/dev/null || true; fi
  rm -rf "$tmp"
}
trap cleanup EXIT

cat >"$tmp/registry.py" <<'PY'
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port_file, log_file = sys.argv[1], sys.argv[2]


class Handler(BaseHTTPRequestHandler):
    def record(self, body):
        with open(log_file, "a", encoding="utf-8") as stream:
            stream.write(json.dumps({"method": self.command, "path": self.path, "body": body}) + "\n")

    def body(self):
        length = int(self.headers.get("content-length", "0"))
        return self.rfile.read(length).decode("utf-8")

    def reply(self, status, text):
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(text)))
        self.end_headers()
        self.wfile.write(text.encode("utf-8"))

    def do_PUT(self):
        body = self.body()
        self.record(body)
        if self.path.startswith("/config/"):
            self.reply(200, "{}")
        else:
            self.reply(404, "{}")

    def do_POST(self):
        body = self.body()
        self.record(body)
        if self.path.startswith("/subjects/") and self.path.endswith("/versions"):
            self.reply(200, '{"id":1}')
        elif self.path.startswith("/compatibility/"):
            self.reply(200, '{"is_compatible":true}')
        else:
            self.reply(404, "{}")

    def log_message(self, *args):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
with open(port_file, "w", encoding="utf-8") as stream:
    stream.write(str(server.server_address[1]))
server.serve_forever()
PY

python3 "$tmp/registry.py" "$tmp/port" "$tmp/requests.log" &
server_pid=$!
for _ in $(seq 1 100); do
  [ -s "$tmp/port" ] && break
  sleep 0.05
done
port="$(cat "$tmp/port")"

(cd "$repo/examples/pluto" && "$sol" contract project >"$tmp/projection.json")
(
  cd "$tmp"
  SCHEMA_REGISTRY_URL="http://127.0.0.1:$port" \
    "$sol" contract apply --projection "$tmp/projection.json" >"$tmp/apply.out"
)
grep -Fq 'contract Charged: registered' "$tmp/apply.out"

python3 - "$tmp/projection.json" "$tmp/requests.log" <<'PY'
import json
import sys

projection = json.load(open(sys.argv[1], encoding="utf-8"))
requests = [json.loads(line) for line in open(sys.argv[2], encoding="utf-8")]
first_seen = {}
for index, request in enumerate(requests):
    first_seen.setdefault((request["method"], request["path"]), index)

for event in projection["events"]:
    subject = event["topic"] + "-value"
    config = first_seen.get(("PUT", f"/config/{subject}"))
    register = first_seen.get(("POST", f"/subjects/{subject}/versions"))
    assert config is not None, f"no FULL compatibility write for {subject}"
    assert register is not None, f"no schema registration for {subject}"
    assert config < register, f"compatibility was not set before registering {subject}"

assert any(request["path"].startswith("/subjects/") for request in requests)
PY

echo "test_contract_reconcile: sol contract apply sets FULL then registers through SCHEMA_REGISTRY_URL"
