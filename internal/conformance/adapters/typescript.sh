#!/usr/bin/env bash
set -euo pipefail

root="${SOL_CONFORMANCE_REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)}"
cd "$root"

adapter="$root/internal/conformance/typescript"
if [ ! -d "$adapter/node_modules" ]; then
  echo "conformance typescript adapter: run 'npm ci --prefix internal/conformance/typescript' first" >&2
  exit 2
fi

exec node "$adapter/adapter.mjs"
