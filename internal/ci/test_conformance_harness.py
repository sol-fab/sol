#!/usr/bin/env python3
"""Behavioral checks for the conformance result validator.

The validator is the place that prevents an adapter from silently omitting an
applicable fixture. These checks pin that refusal and the status vocabulary.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from internal.conformance.run import HarnessError, validate_raw

SCOPE = {
    "svc.built_in_endpoints": {
        "capability": "lifecycle",
        "layer": "core",
    },
    "kafka.wire_format.round_trip": {
        "capability": "kafka",
        "layer": "core",
    },
}


def raw(results: list[object]) -> dict[str, object]:
    return {
        "runtime": {
            "language": "rust",
            "implementation": "test",
            "version": "0",
            "revision": "test",
        },
        "adapter": {"id": "test", "version": "0"},
        "results": results,
    }


def rejected(document: dict[str, object], what: str) -> None:
    try:
        validate_raw(document, SCOPE)
    except HarnessError:
        return
    raise AssertionError(what)


def main() -> None:
    rejected(
        raw([{"fixture_id": "svc.built_in_endpoints", "status": "pass"}]),
        "a missing in-scope fixture must be rejected",
    )
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
            ]
        ),
        "a duplicate fixture result must be rejected",
    )
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
                {"fixture_id": "not.a.fixture", "status": "pass"},
            ]
        ),
        "an unknown fixture result must be rejected",
    )
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "skipped"},
                {"fixture_id": "kafka.wire_format.round_trip", "status": "pass"},
            ]
        ),
        "an unknown status must be rejected",
    )
    accepted = validate_raw(
        raw(
            [
                {
                    "fixture_id": "svc.built_in_endpoints",
                    "status": "not_implemented",
                    "detail": "later",
                },
                {
                    "fixture_id": "kafka.wire_format.round_trip",
                    "status": "pass",
                },
            ]
        ),
        SCOPE,
    )
    assert accepted["results"][0]["capability"] == "lifecycle"
    assert accepted["results"][0]["layer"] == "core"
    assert accepted["results"][0]["detail"] == "later"
    print("test_conformance_harness: ok")


if __name__ == "__main__":
    main()
