#!/usr/bin/env bash
set -euo pipefail

sol="$1"
case "$sol" in
  /*) ;;
  *) sol="$(cd "$(dirname "$sol")" && pwd)/$(basename "$sol")" ;;
esac
repo="$(git -C "$PWD" rev-parse --show-toplevel)"
cd "$repo/examples/pluto"

projection="$("$sol" contract project)"
python3 - "$projection" <<'PY'
import json
import sys

document = json.loads(sys.argv[1])
assert document["version"] == 1, document
events = document["events"]
assert events, "the example workspace declares events"
by_module = {event["module"]: event for event in events}
assert "Charged" in by_module, by_module
charged = by_module["Charged"]
assert charged["topic"] == "pluto-payments-charges", charged
assert charged["partitions"] > 0, charged
assert charged["schema"].startswith("{"), charged
for event in events:
    assert set(event) == {"module", "topic", "partitions", "schema"}, event
PY

echo "test_contract_cli: sol contract project emits the declared v1 projection"
