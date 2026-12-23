#!/usr/bin/env python3
"""Independently verify a conformance result against a fixture set.

This consumes a result document; it never runs an adapter. It recomputes the
canonical fixture digest from a supplied fixture directory and checks that the
document's scope, per-fixture capabilities/layers and summary agree with it.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from internal.conformance.fixtures import (  # noqa: E402
    FixtureError,
    fixtures_for_layer,
    ownership_error,
)

STATUSES = ("pass", "fail", "not_implemented", "not_applicable", "error")
RUNTIMES = {"ocaml", "typescript", "rust", "sol"}


def fail(message: str) -> None:
    raise ValueError(message)


def verify_document(document: Any, fixtures_dir: Path | None = None) -> dict[str, Any]:
    if not isinstance(document, dict):
        fail("result document must be a JSON object")
    if document.get("schema") != "sol-conformance-result/v1":
        fail("result schema must be sol-conformance-result/v1")
    suite = document.get("suite")
    if not isinstance(suite, dict):
        fail("result has no suite object")
    if suite.get("name") != "sol-conformance" or suite.get("version") != 1:
        fail("result names the wrong suite or version")
    run = document.get("run")
    if not isinstance(run, dict):
        fail("result has no run object")
    layer = run.get("layer")
    if not isinstance(layer, str):
        fail("result has no run layer")
    loaded, scope = fixtures_for_layer(layer, fixtures_dir)
    if suite.get("canonicalization") != loaded["canonicalization"]:
        fail(
            "result uses an unsupported fixture canonicalization: "
            f"{suite.get('canonicalization')!r}"
        )
    if suite.get("fixtures_sha256") != loaded["fixtures_sha256"]:
        fail(
            "fixture digest does not match the supplied fixture set: "
            f"{suite.get('fixtures_sha256')!r} != {loaded['fixtures_sha256']!r}"
        )
    runtime = document.get("runtime")
    if not isinstance(runtime, dict):
        fail("result has no runtime provenance")
    language = runtime.get("language")
    if language not in RUNTIMES:
        fail(f"result runtime language {language!r} is invalid")
    expected = {fixture["fixture_id"]: fixture for fixture in scope}
    results = document.get("results")
    if not isinstance(results, list):
        fail("result has no results array")
    seen: set[str] = set()
    counts = {status: 0 for status in STATUSES}
    for result in results:
        if not isinstance(result, dict):
            fail("a result must be an object")
        fixture_id = result.get("fixture_id")
        if not isinstance(fixture_id, str):
            fail("a result has no fixture_id")
        if fixture_id in seen:
            fail(f"result repeats fixture {fixture_id!r}")
        seen.add(fixture_id)
        fixture = expected.get(fixture_id)
        if fixture is None:
            fail(f"result names unknown or out-of-scope fixture {fixture_id!r}")
        if result.get("capability") != fixture["capability"]:
            fail(f"{fixture_id}: capability does not match the fixture")
        if result.get("layer") != fixture["layer"]:
            fail(f"{fixture_id}: layer does not match the fixture")
        status = result.get("status")
        if status not in STATUSES:
            fail(f"{fixture_id}: invalid status {status!r}")
        ownership = ownership_error(
            fixture_id,
            fixture.get("owner", "runtime"),
            language,
            status,
        )
        if ownership is not None:
            fail(ownership)
        counts[status] += 1
    missing = sorted(set(expected) - seen)
    if missing:
        fail("result omits in-scope fixtures: " + ", ".join(missing))
    summary = document.get("summary")
    if not isinstance(summary, dict):
        fail("result has no summary object")
    if any(summary.get(status) != counts[status] for status in STATUSES):
        fail(f"summary does not match results: {summary!r} != {counts!r}")
    adapter = document.get("adapter")
    if not isinstance(adapter, dict):
        fail("result has no adapter provenance")
    return counts


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--result", required=True)
    parser.add_argument("--fixtures", type=Path)
    args = parser.parse_args()
    try:
        document = json.loads(Path(args.result).read_text(encoding="utf-8"))
        counts = verify_document(document, args.fixtures)
    except (OSError, json.JSONDecodeError, FixtureError, ValueError) as error:
        print(f"conformance verify: {error}", file=sys.stderr)
        raise SystemExit(1)
    print(
        "conformance verify: fixture digest matches; "
        + ", ".join(f"{status}={counts[status]}" for status in STATUSES)
    )


if __name__ == "__main__":
    main()
