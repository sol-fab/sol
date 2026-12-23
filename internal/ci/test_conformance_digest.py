#!/usr/bin/env python3
"""Checks that fixture provenance is canonical and independently verifiable."""

from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from internal.conformance.fixtures import (  # noqa: E402
    canonical_json,
    FixtureError,
    fixtures_for_layer,
    load_and_validate,
)
from internal.conformance.verify import verify_document  # noqa: E402


def reversed_keys(value: object) -> object:
    if isinstance(value, dict):
        return {
            key: reversed_keys(item)
            for key, item in reversed(list(value.items()))
        }
    if isinstance(value, list):
        return [reversed_keys(item) for item in value]
    return value


def write_reformatted(target: Path) -> None:
    for source in sorted((ROOT / "internal/specs/conformance/fixtures").glob("*.json")):
        document = json.loads(source.read_text(encoding="utf-8"))
        (target / source.name).write_text(
            json.dumps(reversed_keys(document), indent=3, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )


def expect_fixture_error(directory: Path, action: str) -> None:
    try:
        load_and_validate(directory)
    except FixtureError:
        return
    raise AssertionError(action)


def result_document(loaded: dict[str, object], scope: list[dict[str, object]]) -> dict[str, object]:
    results = []
    counts: dict[str, int] = {}
    for fixture in scope:
        status = "not_applicable" if fixture.get("owner") == "sol" else "not_implemented"
        results.append(
            {
                "fixture_id": fixture["fixture_id"],
                "capability": fixture["capability"],
                "layer": fixture["layer"],
                "status": status,
            }
        )
        counts[status] = counts.get(status, 0) + 1
    return {
        "schema": "sol-conformance-result/v1",
        "suite": {
            "name": "sol-conformance",
            "version": 1,
            "canonicalization": loaded["canonicalization"],
            "fixtures_revision": "test",
            "fixtures_sha256": loaded["fixtures_sha256"],
        },
        "run": {
            "id": "test",
            "layer": "core",
            "generated_at": "2026-12-22T00:00:00Z",
            "environment": {
                "os": "test",
                "os_release": "test",
                "machine": "test",
                "python": "test",
                "ci": False,
                "runner": "test",
            },
        },
        "runtime": {
            "language": "rust",
            "implementation": "test",
            "version": "0",
            "revision": "test",
        },
        "adapter": {"id": "test", "version": "0"},
        "results": results,
        "summary": {
            "pass": counts.get("pass", 0),
            "fail": counts.get("fail", 0),
            "not_implemented": counts.get("not_implemented", 0),
            "not_applicable": counts.get("not_applicable", 0),
            "error": counts.get("error", 0),
        },
    }


def main() -> None:
    assert canonical_json(
        {
            "b": 'a"\\\b\f\n\r\t\x01\x1f\u2028é😀',
            "a": [1, -0, True, None],
        }
    ) == '{"a":[1,0,true,null],"b":"a\\"\\\\\\b\\f\\n\\r\\t\\u0001\\u001f\u2028é😀"}'
    original = load_and_validate()
    with tempfile.TemporaryDirectory(prefix="sol-conformance-digest-") as temp:
        directory = Path(temp)
        write_reformatted(directory)
        reformatted = load_and_validate(directory)
        assert reformatted["fixtures_sha256"] == original["fixtures_sha256"], (
            "reformatting and reordering keys must not change the fixture digest"
        )
        changed = Path(temp) / "kafka.json"
        document = json.loads(changed.read_text(encoding="utf-8"))
        document["fixtures"][0]["summary"] += " (changed)"
        changed.write_text(json.dumps(document), encoding="utf-8")
        assert load_and_validate(directory)["fixtures_sha256"] != original["fixtures_sha256"]

    source = ROOT / "internal/specs/conformance/fixtures/kafka.json"
    with tempfile.TemporaryDirectory(prefix="sol-conformance-lenient-") as temp:
        directory = Path(temp)
        (directory / "kafka.json").write_text(
            source.read_text(encoding="utf-8").replace(
                '"suite": "sol-conformance"',
                '"suite": "sol-conformance", "suite": "sol-conformance"',
                1,
            ),
            encoding="utf-8",
        )
        expect_fixture_error(directory, "duplicate object keys must be rejected")
    with tempfile.TemporaryDirectory(prefix="sol-conformance-float-") as temp:
        directory = Path(temp)
        document = json.loads(source.read_text(encoding="utf-8"))
        document["fixtures"][0]["data"] = {"value": 1.5}
        (directory / "kafka.json").write_text(json.dumps(document), encoding="utf-8")
        expect_fixture_error(directory, "floating-point fixture values must be rejected")
    with tempfile.TemporaryDirectory(prefix="sol-conformance-surrogate-") as temp:
        directory = Path(temp)
        document = json.loads(source.read_text(encoding="utf-8"))
        document["fixtures"][0]["summary"] = "\ud800"
        (directory / "kafka.json").write_text(
            json.dumps(document, ensure_ascii=True),
            encoding="utf-8",
        )
        expect_fixture_error(directory, "surrogate code points must be rejected")
    with tempfile.TemporaryDirectory(prefix="sol-conformance-owner-") as temp:
        directory = Path(temp)
        document = json.loads(source.read_text(encoding="utf-8"))
        document["fixtures"][0]["owner"] = "someone-else"
        (directory / "kafka.json").write_text(json.dumps(document), encoding="utf-8")
        expect_fixture_error(directory, "an unknown fixture owner must be rejected")

    loaded, scope = fixtures_for_layer("core")
    document = result_document(loaded, scope)
    counts = verify_document(document)
    owners = [fixture.get("owner", "runtime") for fixture in scope]
    assert counts["not_applicable"] == owners.count("sol")
    assert counts["not_implemented"] == owners.count("runtime")
    tampered = result_document(loaded, scope)
    tampered["suite"]["fixtures_sha256"] = "sha256:" + "0" * 64
    try:
        verify_document(tampered)
    except ValueError:
        pass
    else:
        raise AssertionError("a mismatched fixture digest must be rejected")
    wrong_canonicalization = result_document(loaded, scope)
    wrong_canonicalization["suite"]["canonicalization"] = "sol-canonical-json/v0"
    try:
        verify_document(wrong_canonicalization)
    except ValueError:
        pass
    else:
        raise AssertionError("an unsupported canonicalization must be rejected")
    wrong_scope = result_document(loaded, scope)
    wrong_scope["run"]["layer"] = "broker"
    try:
        verify_document(wrong_scope)
    except ValueError:
        pass
    else:
        raise AssertionError("a result whose scope does not match its layer must be rejected")
    wrong_owner = result_document(loaded, scope)
    sol_owned = next(
        fixture["fixture_id"]
        for fixture in scope
        if fixture.get("owner") == "sol"
    )
    next(
        result
        for result in wrong_owner["results"]
        if result["fixture_id"] == sol_owned
    )["status"] = "pass"
    try:
        verify_document(wrong_owner)
    except ValueError as error:
        assert "owned by sol" in str(error)
    else:
        raise AssertionError("a language adapter claiming a Sol-owned fixture must be rejected")
    print("test_conformance_digest: ok")


if __name__ == "__main__":
    try:
        main()
    except FixtureError as error:
        print(f"test_conformance_digest: {error}", file=sys.stderr)
        raise SystemExit(1)
