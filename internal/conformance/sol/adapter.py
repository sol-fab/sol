#!/usr/bin/env python3
"""Sol platform adapter for fixtures owned by Sol.

Language adapters are intentionally not asked to execute Sol-owned policy. A
language adapter reports ``not_applicable`` for these fixtures; this adapter
drives the production ``sol contract`` commands and the reference
``Kafka_service.Schema.resolve`` read path against a stub schema registry.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import unquote

ROOT = Path(
    os.environ.get("SOL_CONFORMANCE_REPO_ROOT", Path(__file__).resolve().parents[3])
).resolve()
SOL = Path(os.environ.get("SOL", ROOT / "_build/default/cli/bin/main.exe")).resolve()
RUNTIME_HELPER = Path(
    os.environ.get(
        "SOL_CONFORMANCE_RUNTIME_HELPER",
        ROOT / "_build/default/internal/conformance/sol/runtime_resolve.exe",
    )
).resolve()
ADAPTER_ID = "sol-conformance"
ADAPTER_VERSION = "1"


def fail(message: str) -> None:
    raise AssertionError(message)


def run(
    command: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    merged = os.environ.copy()
    if env:
        merged.update(env)
    return subprocess.run(
        command,
        cwd=cwd,
        env=merged,
        capture_output=True,
        text=True,
    )


class Registry:
    """A stub Confluent registry that records every request."""

    def __init__(self, failure: str | None = None) -> None:
        self.failure = failure
        self.requests: list[tuple[str, str, str]] = []
        self.registered: set[str] = set()
        registry = self

        class Handler(BaseHTTPRequestHandler):
            def body(self) -> str:
                length = int(self.headers.get("content-length", "0"))
                return self.rfile.read(length).decode("utf-8")

            def record(self, body: str) -> None:
                registry.requests.append((self.command, self.path, body))

            def reply(self, status: int, payload: dict[str, Any]) -> None:
                body = json.dumps(payload).encode("utf-8")
                self.send_response(status)
                self.send_header("content-type", "application/json")
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_PUT(self) -> None:
                body = self.body()
                self.record(body)
                if not self.path.startswith("/config/"):
                    self.reply(404, {})
                    return
                if registry.failure == "config":
                    self.reply(500, {"error_code": 50001, "message": "boom"})
                    return
                self.reply(200, {})

            def do_POST(self) -> None:
                body = self.body()
                self.record(body)
                versions = re.fullmatch(r"/subjects/(.+)/versions", self.path)
                if versions:
                    subject = unquote(versions.group(1))
                    if registry.failure == "register":
                        self.reply(500, {"error_code": 50001, "message": "boom"})
                        return
                    registry.registered.add(subject)
                    self.reply(201, {"id": 1})
                    return
                if self.path.startswith("/compatibility/"):
                    self.reply(200, {"is_compatible": True})
                    return
                lookup = re.fullmatch(r"/subjects/([^/]+)", self.path)
                if lookup:
                    subject = unquote(lookup.group(1))
                    if subject in registry.registered:
                        self.reply(200, {"id": 1})
                    else:
                        self.reply(404, {"error_code": 40401, "message": "Subject not found"})
                    return
                self.reply(404, {})

            def log_message(self, *args: object) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)


def projection_from_workspace(
    temp: Path,
    topic: str,
) -> tuple[Path, dict[str, Any], Path, Path]:
    created = run([str(SOL), "new", "workspace", "solconformance"], cwd=temp)
    if created.returncode != 0:
        fail(f"sol new workspace failed: {created.stderr.strip()}")
    workspace = temp / "solconformance"
    event_files = sorted(workspace.glob("events/**/sol.toml"))
    if len(event_files) != 1:
        fail(f"expected one generated event declaration, found {len(event_files)}")
    event_file = event_files[0]
    text = event_file.read_text(encoding="utf-8")
    replaced, count = re.subn(
        r'(?m)^topic\s*=\s*"[^"]*"$',
        f'topic = "{topic}"',
        text,
    )
    if count != 1:
        fail(f"expected one generated topic declaration, found {count}")
    event_file.write_text(replaced, encoding="utf-8")

    projected = run([str(SOL), "contract", "project"], cwd=workspace)
    if projected.returncode != 0:
        fail(f"sol contract project failed: {projected.stderr.strip()}")
    try:
        projection = json.loads(projected.stdout)
    except json.JSONDecodeError as error:
        fail(f"sol contract project did not emit JSON: {error}")
    events = projection.get("events")
    if projection.get("version") != 1 or not isinstance(events, list) or len(events) != 1:
        fail(f"projection was not one v1 event: {projection!r}")
    event = events[0]
    if event.get("topic") != topic:
        fail(f"projection topic was {event.get('topic')!r}, expected {topic!r}")

    projection_path = temp / "projection.json"
    projection_path.write_text(f"{json.dumps(projection, indent=2)}\n", encoding="utf-8")
    schema_path = temp / "schema.json"
    schema_path.write_text(str(event.get("schema", "")), encoding="utf-8")
    return workspace, event, projection_path, schema_path


def requests_matching(requests: list[tuple[str, str, str]], path: str) -> list[int]:
    return [
        index
        for index, (_, request_path, _) in enumerate(requests)
        if request_path == path
    ]


def check_runtime_read(
    registry: Registry,
    *,
    topic: str,
    schema_path: Path,
    expect_id: int | None,
) -> None:
    if not RUNTIME_HELPER.is_file():
        fail(
            "runtime resolve helper is not built; run "
            "`dune build internal/conformance/sol/runtime_resolve.exe`"
        )
    subject = f"{topic}-value"
    command = [
        str(RUNTIME_HELPER),
        "--registry-url",
        registry.url,
        "--topic",
        topic,
        "--schema-file",
        str(schema_path),
    ]
    if expect_id is None:
        command.append("--expect-unregistered")
    else:
        command.extend(["--expect-id", str(expect_id)])
    before = len(registry.requests)
    result = run(command, cwd=ROOT)
    if result.returncode != 0:
        fail(
            f"runtime read probe failed: "
            f"{(result.stderr or result.stdout).strip()}"
        )
    added = registry.requests[before:]
    expected_lookup = ("POST", f"/subjects/{subject}")
    unexpected = [
        (method, path)
        for method, path, _ in added
        if (method, path) != expected_lookup
    ]
    if unexpected:
        fail(f"runtime read issued non-lookup requests: {unexpected!r}")
    if not added:
        fail("runtime read did not issue the expected registry lookup")


def check_registration(data: dict[str, Any]) -> str:
    topic = data["given"]["topic"]
    expected_subject = data["expect"]["subject"]
    if expected_subject != f"{topic}-value":
        fail(
            f"fixture subject {expected_subject!r} is not {topic!r} + '-value'"
        )

    with tempfile.TemporaryDirectory(prefix="sol-conformance-") as temporary:
        temp = Path(temporary)
        workspace, event, projection_path, schema_path = projection_from_workspace(
            temp, topic
        )
        if not event.get("schema"):
            fail("projection event has no schema")

        registry = Registry()
        try:
            applied = run(
                [str(SOL), "contract", "apply", "--projection", str(projection_path)],
                cwd=workspace,
                env={"SCHEMA_REGISTRY_URL": registry.url},
            )
            if applied.returncode != 0:
                fail(
                    f"sol contract apply failed: "
                    f"{(applied.stderr or applied.stdout).strip()}"
                )
            config_path = f"/config/{expected_subject}"
            register_path = f"/subjects/{expected_subject}/versions"
            config_positions = requests_matching(registry.requests, config_path)
            register_positions = requests_matching(registry.requests, register_path)
            if len(config_positions) != 1 or len(register_positions) != 1:
                fail(
                    "registration emitted unexpected write requests: "
                    f"{[(method, path) for method, path, _ in registry.requests]!r}"
                )
            if config_positions[0] >= register_positions[0]:
                fail("FULL compatibility was not set before registration")

            check_runtime_read(
                registry,
                topic=topic,
                schema_path=schema_path,
                expect_id=1,
            )
            check_runtime_read(
                registry,
                topic=f"{topic}-unregistered",
                schema_path=schema_path,
                expect_id=None,
            )
        finally:
            registry.close()

        config_failure = Registry("config")
        try:
            rejected = run(
                [str(SOL), "contract", "apply", "--projection", str(projection_path)],
                cwd=workspace,
                env={"SCHEMA_REGISTRY_URL": config_failure.url},
            )
            if rejected.returncode == 0:
                fail("sol contract apply succeeded despite a failed compatibility write")
            if not requests_matching(
                config_failure.requests, f"/config/{expected_subject}"
            ):
                fail("compatibility failure probe did not attempt the FULL write")
            if requests_matching(
                config_failure.requests,
                f"/subjects/{expected_subject}/versions",
            ):
                fail("registration was attempted after the compatibility write failed")
        finally:
            config_failure.close()

        register_failure = Registry("register")
        try:
            rejected = run(
                [str(SOL), "contract", "apply", "--projection", str(projection_path)],
                cwd=workspace,
                env={"SCHEMA_REGISTRY_URL": register_failure.url},
            )
            if rejected.returncode == 0:
                fail("sol contract apply succeeded despite a failed registration")
            if not requests_matching(
                register_failure.requests,
                f"/config/{expected_subject}",
            ):
                fail("registration failure probe did not attempt the FULL write")
            if not requests_matching(
                register_failure.requests,
                f"/subjects/{expected_subject}/versions",
            ):
                fail("registration failure probe did not attempt registration")
        finally:
            register_failure.close()

    return (
        "projected one v1 event; subject came from <topic>-value; FULL preceded "
        "registration; compatibility and registration failures were fatal; "
        "runtime resolve read the registered id, rejected an unregistered "
        "subject, and issued no writes"
    )


def sol_version() -> str:
    result = run([str(SOL), "--version"], cwd=ROOT)
    if result.returncode != 0:
        return "unknown"
    return result.stdout.strip() or "unknown"


def git_revision() -> str:
    result = run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], cwd=ROOT)
    if result.returncode != 0:
        return "unknown"
    return result.stdout.strip() or "unknown"


def load_fixtures(directory: Path) -> list[dict[str, Any]]:
    fixtures: list[dict[str, Any]] = []
    for path in sorted(directory.glob("*.json")):
        document = json.loads(path.read_text(encoding="utf-8"))
        for fixture in document["fixtures"]:
            fixtures.append(
                {
                    "id": fixture["id"],
                    "layer": fixture["layer"],
                    "owner": fixture.get("owner", "runtime"),
                    "data": fixture["data"],
                }
            )
    return fixtures


def main() -> int:
    fixtures_dir = os.environ.get("SOL_CONFORMANCE_FIXTURES_DIR")
    layer = os.environ.get("SOL_CONFORMANCE_LAYER", "core")
    out = os.environ.get("SOL_CONFORMANCE_OUT")
    if not fixtures_dir or not out:
        print(
            "sol adapter: SOL_CONFORMANCE_FIXTURES_DIR and SOL_CONFORMANCE_OUT are required",
            file=sys.stderr,
        )
        return 2

    fixtures = [
        fixture
        for fixture in load_fixtures(Path(fixtures_dir))
        if fixture["layer"] == layer
    ]
    results: list[dict[str, Any]] = []
    for fixture in fixtures:
        if fixture["owner"] != "sol":
            results.append(
                {
                    "fixture_id": fixture["id"],
                    "status": "not_applicable",
                    "detail": "owned by a language runtime",
                }
            )
            continue
        if fixture["id"] != "contract.subject_and_registration":
            results.append(
                {
                    "fixture_id": fixture["id"],
                    "status": "fail",
                    "detail": f"no Sol adapter for fixture {fixture['id']}",
                }
            )
            continue
        try:
            detail = check_registration(fixture["data"])
            results.append(
                {"fixture_id": fixture["id"], "status": "pass", "detail": detail}
            )
        except Exception as error:  # noqa: BLE001 - adapter reports the failure as evidence
            results.append(
                {"fixture_id": fixture["id"], "status": "fail", "detail": str(error)}
            )

    raw = {
        "runtime": {
            "language": "sol",
            "implementation": "sol contract project/apply + Kafka_service.Schema.resolve",
            "version": sol_version(),
            "revision": git_revision(),
        },
        "adapter": {"id": ADAPTER_ID, "version": ADAPTER_VERSION},
        "results": results,
    }
    Path(out).write_text(f"{json.dumps(raw, indent=2)}\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
