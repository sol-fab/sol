#!/usr/bin/env python3
"""Load conformance fixtures, run one runtime adapter and write its result.

The harness is deliberately small: it validates the fixture set, invokes an
adapter command, validates that adapter's reported results and adds the
provenance the result schema requires. It does not implement the behavior
checks itself; each runtime adapter translates the fixtures into its own
tests.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import platform
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from internal.conformance.fixtures import (  # noqa: E402
    CANONICALIZATION,
    FixtureError,
    fixtures_for_layer,
    ownership_error,
)

ADAPTERS = Path(__file__).resolve().parent / "adapters.json"
STATUSES = {"pass", "fail", "not_implemented", "not_applicable", "error"}
RUNTIMES = {"ocaml", "typescript", "rust", "sol"}


class HarnessError(Exception):
    pass


def git_revision() -> str:
    try:
        result = subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"],
            check=True,
            capture_output=True,
            text=True,
        )
        return result.stdout.strip() or "unknown"
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def run_id(explicit: str | None) -> str:
    if explicit:
        return explicit
    value = os.environ.get("SOL_CONFORMANCE_RUN_ID", "").strip()
    if value:
        return value
    value = os.environ.get("GITHUB_RUN_ID", "").strip()
    if value:
        attempt = os.environ.get("GITHUB_RUN_ATTEMPT", "").strip()
        return f"{value}-{attempt}" if attempt else value
    return "local"


def environment() -> dict[str, Any]:
    return {
        "os": platform.system(),
        "os_release": platform.release(),
        "machine": platform.machine(),
        "python": platform.python_version(),
        "ci": os.environ.get("CI", "").lower() in {"1", "true", "yes"},
        "runner": os.environ.get("GITHUB_RUNNER_NAME")
        or os.environ.get("RUNNER_NAME")
        or "local",
    }


def adapter_command(adapter: str) -> list[str]:
    try:
        registry = json.loads(ADAPTERS.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise HarnessError(f"could not read {ADAPTERS.relative_to(ROOT)}: {error}")
    entry = registry.get(adapter)
    if not isinstance(entry, dict):
        raise HarnessError(f"unknown adapter {adapter!r}")
    command = entry.get("command")
    if not isinstance(command, list) or not command or not all(
        isinstance(part, str) for part in command
    ):
        raise HarnessError(f"adapter {adapter!r} has no command list")
    return command


def validate_raw(raw: Any, scope: dict[str, dict[str, Any]]) -> dict[str, Any]:
    if not isinstance(raw, dict):
        raise HarnessError("adapter output must be a JSON object")
    runtime = raw.get("runtime")
    if not isinstance(runtime, dict):
        raise HarnessError("adapter output has no runtime object")
    if runtime.get("language") not in RUNTIMES:
        raise HarnessError(f"adapter runtime language {runtime.get('language')!r} is invalid")
    for field in ("implementation", "version", "revision"):
        if not isinstance(runtime.get(field), str):
            raise HarnessError(f"adapter runtime has no {field}")
    adapter = raw.get("adapter")
    if not isinstance(adapter, dict):
        raise HarnessError("adapter output has no adapter object")
    for field in ("id", "version"):
        if not isinstance(adapter.get(field), str):
            raise HarnessError(f"adapter output has no adapter {field}")
    results = raw.get("results")
    if not isinstance(results, list):
        raise HarnessError("adapter output has no results list")
    seen: set[str] = set()
    normalized: list[dict[str, Any]] = []
    for result in results:
        if not isinstance(result, dict):
            raise HarnessError("an adapter result must be an object")
        fixture_id = result.get("fixture_id")
        if not isinstance(fixture_id, str):
            raise HarnessError("an adapter result has no fixture_id")
        if fixture_id not in scope:
            raise HarnessError(f"adapter reported unknown or out-of-scope fixture {fixture_id!r}")
        if fixture_id in seen:
            raise HarnessError(f"adapter reported fixture {fixture_id!r} more than once")
        seen.add(fixture_id)
        status = result.get("status")
        if status not in STATUSES:
            raise HarnessError(
                f"fixture {fixture_id!r} has invalid status {status!r}"
            )
        ownership = ownership_error(
            fixture_id,
            scope[fixture_id].get("owner", "runtime"),
            runtime["language"],
            status,
        )
        if ownership is not None:
            raise HarnessError(ownership)
        normalized_result: dict[str, Any] = {
            "fixture_id": fixture_id,
            "capability": scope[fixture_id]["capability"],
            "layer": scope[fixture_id]["layer"],
            "status": status,
        }
        for optional in ("detail", "evidence"):
            if optional in result and not isinstance(result[optional], str):
                raise HarnessError(
                    f"fixture {fixture_id!r} {optional} must be a string"
                )
            if optional in result:
                normalized_result[optional] = result[optional]
        normalized.append(normalized_result)
    missing = sorted(set(scope) - seen)
    if missing:
        raise HarnessError(
            "adapter omitted in-scope fixture(s): "
            + ", ".join(missing)
            + " (report not_implemented/not_applicable explicitly)"
        )
    return {
        "runtime": runtime,
        "adapter": adapter,
        "results": normalized,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--adapter", required=True)
    parser.add_argument("--layer", default="core")
    parser.add_argument("--out", help="result file; default conformance-results/<adapter>-<layer>.json")
    parser.add_argument("--run-id")
    args = parser.parse_args()

    try:
        loaded, scope_fixtures = fixtures_for_layer(args.layer)
        if not scope_fixtures:
            raise HarnessError(f"no fixtures in layer {args.layer!r}")
        scope = {
            fixture["fixture_id"]: fixture for fixture in scope_fixtures
        }
        command = adapter_command(args.adapter)
        with tempfile.TemporaryDirectory(prefix="sol-conformance-") as temp:
            raw_path = Path(temp) / "adapter-result.json"
            env = os.environ.copy()
            env.update(
                {
                    "SOL_CONFORMANCE_FIXTURES_DIR": str(
                        ROOT / "internal" / "specs" / "conformance" / "fixtures"
                    ),
                    "SOL_CONFORMANCE_LAYER": args.layer,
                    "SOL_CONFORMANCE_OUT": str(raw_path),
                    "SOL_CONFORMANCE_REPO_ROOT": str(ROOT),
                }
            )
            completed = subprocess.run(command, cwd=ROOT, env=env)
            if completed.returncode != 0:
                raise HarnessError(
                    f"adapter {args.adapter!r} exited with {completed.returncode}"
                )
            try:
                raw = json.loads(raw_path.read_text(encoding="utf-8"))
            except OSError as error:
                raise HarnessError(f"adapter wrote no result file: {error}")
            except json.JSONDecodeError as error:
                raise HarnessError(f"adapter result is not JSON: {error}")
        normalized = validate_raw(raw, scope)
        summary = {status: 0 for status in sorted(STATUSES)}
        for result in normalized["results"]:
            summary[result["status"]] += 1
        result = {
            "schema": "sol-conformance-result/v1",
            "suite": {
                "name": "sol-conformance",
                "version": 1,
                "canonicalization": CANONICALIZATION,
                "fixtures_revision": git_revision(),
                "fixtures_sha256": loaded["fixtures_sha256"],
            },
            "run": {
                "id": run_id(args.run_id),
                "layer": args.layer,
                "generated_at": datetime.datetime.now(datetime.timezone.utc)
                .isoformat(timespec="seconds")
                .replace("+00:00", "Z"),
                "environment": environment(),
            },
            "runtime": normalized["runtime"],
            "adapter": normalized["adapter"],
            "results": normalized["results"],
            "summary": summary,
        }
        out = (
            Path(args.out)
            if args.out
            else ROOT / "conformance-results" / f"{args.adapter}-{args.layer}.json"
        )
        text = json.dumps(result, indent=2) + "\n"
        if str(out) == "-":
            sys.stdout.write(text)
        else:
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text, encoding="utf-8")
            print(
                f"conformance {args.adapter}/{args.layer}: "
                + ", ".join(f"{count} {status}" for status, count in summary.items())
                + f" -> {out}"
            )
        if summary["fail"] or summary["error"]:
            raise SystemExit(1)
    except (FixtureError, HarnessError) as error:
        print(f"conformance: {error}", file=sys.stderr)
        raise SystemExit(2)


if __name__ == "__main__":
    main()
