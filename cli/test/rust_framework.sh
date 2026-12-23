#!/usr/bin/env bash
# Local evidence for the Rust framework and its scaffolds.
#
# This is the evidence link for the README's Rust rows: it builds and tests the
# first-party crates, then scaffolds one unit of every primitive with
# `sol new --language rust` and compiles each against those crates. It is a
# local/compile check, not a cluster golden path.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

if command -v opam >/dev/null; then
  eval "$(opam env 2>/dev/null)"
fi

cargo fmt --all -- --check
cargo test --workspace

if [ "${1:-}" = "--framework-only" ]; then
  exit 0
fi

dune build cli/bin/main.exe
sol="$root/_build/default/cli/bin/main.exe"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

(
  cd "$scratch"
  "$sol" new workspace demo >/dev/null
  cd demo
  "$sol" new svc payments/refund --language rust >/dev/null
  "$sol" new worker comms/audit --language rust >/dev/null
  "$sol" new fn billing/ledger --language rust >/dev/null
  "$sol" check >/dev/null

  python3 - "$root" <<'PY'
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
units = [
    "app/payments/refund_svc/Cargo.toml",
    "app/comms/audit_worker/Cargo.toml",
    "app/billing/ledger_fn/Cargo.toml",
]
for unit in units:
    path = Path(unit)
    text = path.read_text()
    for crate in ("sol-obs", "sol-svc", "sol-kafka", "sol-worker", "sol-fn"):
        text = re.sub(
            rf'{crate} = \{{ git = "[^"]+", rev = "[^"]+", package = "{crate}" \}}',
            f'{crate} = {{ path = "{root / "framework" / "rust" / crate}" }}',
            text,
        )
    path.write_text(text)
PY

  cargo check --manifest-path app/payments/refund_svc/Cargo.toml
  cargo check --manifest-path app/comms/audit_worker/Cargo.toml
  cargo check --manifest-path app/billing/ledger_fn/Cargo.toml
)
