#!/usr/bin/env bash
set -euo pipefail

root="${SOL_CONFORMANCE_REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)}"
cd "$root"

exec dune exec internal/conformance/ocaml/sol_conformance_ocaml.exe
