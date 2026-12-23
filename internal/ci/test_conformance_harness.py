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

OWNED_SCOPE = {
    "svc.built_in_endpoints": {
        "capability": "lifecycle",
        "layer": "core",
    },
    "contract.subject_and_registration": {
        "capability": "contract-projection",
        "layer": "core",
        "owner": "sol",
    },
}


def raw(results: list[object], language: str = "rust") -> dict[str, object]:
    return {
        "runtime": {
            "language": language,
            "implementation": "test",
            "version": "0",
            "revision": "test",
        },
        "adapter": {"id": "test", "version": "0"},
        "results": results,
    }


def rejected(document: dict[str, object], what: str, scope: dict[str, object] = SCOPE) -> None:
    try:
        validate_raw(document, scope)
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
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
                {"fixture_id": "contract.subject_and_registration", "status": "pass"},
            ]
        ),
        "a language adapter must not claim a Sol-owned fixture passed",
        OWNED_SCOPE,
    )
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
                {
                    "fixture_id": "contract.subject_and_registration",
                    "status": "not_applicable",
                },
            ],
            "sol",
        ),
        "the Sol adapter must not claim a runtime-owned fixture passed",
        OWNED_SCOPE,
    )
    rejected(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "not_applicable"},
                {
                    "fixture_id": "contract.subject_and_registration",
                    "status": "not_applicable",
                },
            ],
            "sol",
        ),
        "the owning Sol adapter must not mark its own fixture not_applicable",
        OWNED_SCOPE,
    )
    accepted_sol = validate_raw(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "not_applicable"},
                {"fixture_id": "contract.subject_and_registration", "status": "pass"},
            ],
            "sol",
        ),
        OWNED_SCOPE,
    )
    assert accepted_sol["results"][1]["status"] == "pass"
    accepted_language = validate_raw(
        raw(
            [
                {"fixture_id": "svc.built_in_endpoints", "status": "pass"},
                {
                    "fixture_id": "contract.subject_and_registration",
                    "status": "not_applicable",
                },
            ]
        ),
        OWNED_SCOPE,
    )
    assert accepted_language["results"][1]["status"] == "not_applicable"
    print("test_conformance_harness: ok")


if __name__ == "__main__":
    main()
