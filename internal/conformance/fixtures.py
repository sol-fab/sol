"""Load and validate the normative conformance fixtures.

This module owns the fixture envelope validation and the fixture-set digest.
The runtime adapters execute behavior; this module never interprets a fixture's
``data`` field.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
FIXTURES_DIR = ROOT / "internal" / "specs" / "conformance" / "fixtures"
LAYERS = {"core", "broker", "cluster", "cloud"}
OWNERS = {"runtime", "sol"}
PLATFORM_RUNTIME = "sol"
CANONICALIZATION = "sol-canonical-json/v1"
EXPECTED_CAPABILITIES = {
    "lifecycle.json": "lifecycle",
    "kafka.json": "kafka",
    "contract-projection.json": "contract-projection",
    "identity-telemetry.json": "identity-telemetry",
}


class FixtureError(Exception):
    """The fixture set is not structurally valid."""


def ownership_error(
    fixture_id: str,
    owner: str,
    runtime_language: str,
    status: str,
) -> str | None:
    """Return why a result violates fixture ownership, if it does.

    An adapter for a different ownership class must report ``not_applicable``;
    the owning adapter cannot use ``not_applicable`` for its own fixture. This
    keeps scope (``not_applicable``) separate from evidence (a pass/fail result).
    """

    platform_owner = owner == "sol"
    platform_runtime = runtime_language == PLATFORM_RUNTIME
    if platform_owner != platform_runtime:
        if status != "not_applicable":
            return (
                f"{fixture_id}: fixture is owned by {owner}; "
                f"a {runtime_language} adapter must report not_applicable, not {status}"
            )
        return None
    if platform_owner and status == "not_applicable":
        return f"{fixture_id}: fixture is owned by Sol; its Sol adapter cannot report not_applicable"
    return None


def _fail(path: Path, message: str) -> None:
    raise FixtureError(f"{_relative(path)}: {message}")


def _relative(path: Path) -> str:
    try:
        return str(path.resolve().relative_to(ROOT))
    except ValueError:
        return path.name


def canonical_json(value: Any) -> str:
    """Canonical JSON v1: sorted keys, UTF-8 output, no extra whitespace."""

    return json.dumps(
        value,
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
    )


def _no_duplicate_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate object key {key!r}")
        result[key] = value
    return result


def _validate_scalar_format(path: Path, value: Any) -> None:
    if isinstance(value, dict):
        for key, item in value.items():
            if any(0xD800 <= ord(character) <= 0xDFFF for character in key):
                _fail(path, f"object key {key!r} contains a surrogate code point")
            _validate_scalar_format(path, item)
        return
    if isinstance(value, list):
        for item in value:
            _validate_scalar_format(path, item)
        return
    if isinstance(value, bool) or value is None:
        return
    if isinstance(value, int):
        if not -(2**63) <= value < 2**63:
            _fail(path, f"integer {value} is outside the signed 64-bit range")
        return
    if isinstance(value, float):
        _fail(path, "floating-point numbers are not allowed in fixture data")
    if isinstance(value, str):
        if any(0xD800 <= ord(character) <= 0xDFFF for character in value):
            _fail(path, f"string {value!r} contains a surrogate code point")
        return


def load_and_validate(
    directory: Path | None = None,
) -> dict[str, Any]:
    """Return the loaded documents, flattened fixtures and fixture digest.

    The digest is over the canonical representation of the parsed fixture set,
    not the source files' whitespace or key order.
    """

    base = directory or FIXTURES_DIR
    files = sorted(base.glob("*.json"), key=lambda path: path.name)
    if not files:
        raise FixtureError(f"no fixtures under {base}")
    documents: list[dict[str, Any]] = []
    loaded_files: list[tuple[Path, dict[str, Any]]] = []
    fixtures: list[dict[str, Any]] = []
    seen: dict[str, str] = {}
    for path in files:
        try:
            raw = path.read_bytes()
        except OSError as error:
            _fail(path, str(error))
        try:
            document = json.loads(raw, object_pairs_hook=_no_duplicate_keys)
        except ValueError as error:
            _fail(path, str(error))
        if not isinstance(document, dict):
            _fail(path, "fixture file must be a JSON object")
        if document.get("suite") != "sol-conformance":
            _fail(path, "suite must be 'sol-conformance'")
        if document.get("version") != 1:
            _fail(path, "version must be 1")
        _validate_scalar_format(path, document)
        capability = document.get("capability")
        if capability != EXPECTED_CAPABILITIES.get(path.name):
            _fail(
                path,
                f"capability {capability!r} does not match the expected "
                f"{EXPECTED_CAPABILITIES.get(path.name)!r}",
            )
        sources = document.get("normative_sources")
        if not isinstance(sources, list) or not sources:
            _fail(path, "normative_sources must be a non-empty list")
        for source in sources:
            if not isinstance(source, str) or not (ROOT / source).is_file():
                _fail(path, f"normative source {source!r} does not exist")
        document_fixtures = document.get("fixtures")
        if not isinstance(document_fixtures, list) or not document_fixtures:
            _fail(path, "fixtures must be a non-empty list")
        for fixture in document_fixtures:
            if not isinstance(fixture, dict):
                _fail(path, "a fixture must be an object")
            identifier = fixture.get("id")
            if not isinstance(identifier, str) or not identifier:
                _fail(path, "a fixture has no id")
            if identifier in seen:
                _fail(path, f"fixture id {identifier!r} also appears in {seen[identifier]}")
            seen[identifier] = _relative(path)
            summary = fixture.get("summary")
            if not isinstance(summary, str) or not summary:
                _fail(path, f"fixture {identifier!r} has no summary")
            layer = fixture.get("layer")
            if layer not in LAYERS:
                _fail(
                    path,
                    f"fixture {identifier!r} has layer {layer!r}; expected one of "
                    f"{sorted(LAYERS)}",
                )
            owner = fixture.get("owner", "runtime")
            if owner not in OWNERS:
                _fail(
                    path,
                    f"fixture {identifier!r} has owner {owner!r}; expected one of "
                    f"{sorted(OWNERS)}",
                )
            if not isinstance(fixture.get("data"), dict):
                _fail(path, f"fixture {identifier!r} has no data object")
            fixtures.append(
                {
                    "fixture_id": identifier,
                    "capability": capability,
                    "layer": layer,
                    "owner": owner,
                    "summary": summary,
                    "data": fixture["data"],
                    "source": _relative(path),
                }
            )
        documents.append(document)
        loaded_files.append((path, document))
    canonical_set = {
        "files": [
            {"path": path.name, "document": document}
            for path, document in loaded_files
        ]
    }
    digest = hashlib.sha256(canonical_json(canonical_set).encode("utf-8")).hexdigest()
    return {
        "files": [_relative(path) for path in files],
        "documents": documents,
        "fixtures": fixtures,
        "fixtures_sha256": "sha256:" + digest,
        "canonicalization": CANONICALIZATION,
    }


def fixtures_for_layer(
    layer: str,
    directory: Path | None = None,
) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    """Return the fixture-set metadata and the fixtures in one layer."""

    if layer not in LAYERS:
        raise FixtureError(f"unknown conformance layer {layer!r}")
    loaded = load_and_validate(directory)
    return loaded, [
        fixture for fixture in loaded["fixtures"] if fixture["layer"] == layer
    ]
