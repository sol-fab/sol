#!/usr/bin/env bash
set -euo pipefail

root="${SOL_CONFORMANCE_REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)}"
cd "$root"

exec python3 "$root/internal/conformance/sol/adapter.py"
