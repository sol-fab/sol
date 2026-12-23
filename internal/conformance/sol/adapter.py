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

CAPABILITY_REQUIREMENTS = {
    "svc": "required",
    "worker": "required",
    "fn": "required",
    "jobs": "capability_specific",
    "outbox": "capability_specific",
}
METRIC_LABEL_VALUES = {
    "method": ["GET", "POST", "PUT", "PATCH", "DELETE", "OTHER"],
    "status_class": ["2xx", "3xx", "4xx", "5xx"],
}
EXPECTED_METRICS = {
    "sol_svc_requests_total": {
        "capability": "svc",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"method", "route", "status_class"},
        "label_values": METRIC_LABEL_VALUES,
    },
    "sol_svc_request_duration_seconds": {
        "capability": "svc",
        "requirement": "required",
        "type": "histogram",
        "unit": "seconds",
        "labels": {"method", "route"},
    },
    "sol_worker_messages_total": {
        "capability": "worker",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"status"},
        "label_values": {"status": ["ok", "fail", "ack_failed"]},
    },
    "sol_worker_message_duration_seconds": {
        "capability": "worker",
        "requirement": "required",
        "type": "histogram",
        "unit": "seconds",
        "labels": set(),
    },
    "sol_worker_decode_errors_total": {
        "capability": "worker",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": set(),
    },
    "sol_worker_assigned_partitions": {
        "capability": "worker",
        "requirement": "optional",
        "type": "gauge",
        "unit": "1",
        "labels": set(),
    },
    "sol_fn_invocations_total": {
        "capability": "fn",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"status"},
        "label_values": {"status": ["ok", "error", "cancelled"]},
    },
    "sol_fn_duration_seconds": {
        "capability": "fn",
        "requirement": "required",
        "type": "histogram",
        "unit": "seconds",
        "labels": set(),
    },
    "sol_jobs_processed_total": {
        "capability": "jobs",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"status", "kind"},
        "label_values": {"status": ["ok", "retry", "failed"]},
    },
    "sol_jobs_job_duration_seconds": {
        "capability": "jobs",
        "requirement": "required",
        "type": "histogram",
        "unit": "seconds",
        "labels": {"kind"},
    },
    "sol_jobs_handler_outcomes_total": {
        "capability": "jobs",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"status", "kind"},
        "label_values": {"status": ["ok", "error"]},
    },
    "sol_jobs_queue_errors_total": {
        "capability": "jobs",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"kind", "action", "reason"},
        "label_values": {
            "action": ["renew", "complete", "retry", "fail"],
            "reason": ["database_error", "lease_lost"],
        },
    },
    "sol_outbox_published_total": {
        "capability": "outbox",
        "requirement": "required",
        "type": "counter",
        "unit": "1",
        "labels": {"kind", "status"},
        "label_values": {"status": ["ok", "failed", "mark_failed"]},
    },
    "sol_outbox_pending": {
        "capability": "outbox",
        "requirement": "required",
        "type": "gauge",
        "unit": "1",
        "labels": {"kind"},
    },
    "sol_outbox_oldest_pending_seconds": {
        "capability": "outbox",
        "requirement": "required",
        "type": "gauge",
        "unit": "seconds",
        "labels": {"kind"},
    },
}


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


def check_metrics_vocabulary(data: dict[str, Any]) -> str:
    capabilities = data.get("capabilities")
    if not isinstance(capabilities, dict):
        fail("metrics.vocabulary: capabilities must be an object")
    if set(capabilities) != set(CAPABILITY_REQUIREMENTS):
        fail(
            "metrics.vocabulary: capability set was "
            f"{sorted(capabilities)!r}, expected {sorted(CAPABILITY_REQUIREMENTS)!r}"
        )
    for name, expected_requirement in CAPABILITY_REQUIREMENTS.items():
        capability = capabilities[name]
        if not isinstance(capability, dict):
            fail(f"metrics.vocabulary: capability {name!r} must be an object")
        if capability.get("requirement") != expected_requirement:
            fail(
                f"metrics.vocabulary: capability {name!r} requirement was "
                f"{capability.get('requirement')!r}, expected {expected_requirement!r}"
            )
        description = capability.get("description")
        if not isinstance(description, str) or not description.strip():
            fail(f"metrics.vocabulary: capability {name!r} has no description")

    helpers = data.get("label_helpers")
    if not isinstance(helpers, dict):
        fail("metrics.vocabulary: label_helpers must be an object")
    method = helpers.get("method")
    route = helpers.get("route")
    status_class = helpers.get("status_class")
    if not isinstance(method, dict) or not isinstance(route, dict) or not isinstance(
        status_class, dict
    ):
        fail("metrics.vocabulary: label_helpers must define method, route and status_class")
    if set(method.get("values", [])) != set(METRIC_LABEL_VALUES["method"]):
        fail(
            "metrics.vocabulary: method label values were "
            f"{method.get('values')!r}, expected {METRIC_LABEL_VALUES['method']!r}"
        )
    if method.get("fallback") != "OTHER":
        fail("metrics.vocabulary: method fallback must be OTHER")
    if set(status_class.get("values", [])) != set(METRIC_LABEL_VALUES["status_class"]):
        fail(
            "metrics.vocabulary: status_class label values were "
            f"{status_class.get('values')!r}, expected {METRIC_LABEL_VALUES['status_class']!r}"
        )
    if route.get("fallback") != "unmatched":
        fail("metrics.vocabulary: route fallback must be unmatched")
    if not isinstance(route.get("value"), str) or not route["value"].strip():
        fail("metrics.vocabulary: route label meaning is missing")
    if not isinstance(status_class.get("derivation"), str) or not status_class[
        "derivation"
    ].strip():
        fail("metrics.vocabulary: status_class derivation is missing")

    metrics = data.get("metrics")
    if not isinstance(metrics, list):
        fail("metrics.vocabulary: metrics must be a list")
    actual = {}
    for metric in metrics:
        if not isinstance(metric, dict):
            fail("metrics.vocabulary: every metric must be an object")
        name = metric.get("name")
        if not isinstance(name, str) or not name:
            fail("metrics.vocabulary: a metric has no name")
        if name in actual:
            fail(f"metrics.vocabulary: duplicate metric {name!r}")
        actual[name] = metric
    if set(actual) != set(EXPECTED_METRICS):
        fail(
            "metrics.vocabulary: metric set was "
            f"{sorted(actual)!r}, expected {sorted(EXPECTED_METRICS)!r}"
        )

    for name, expected in EXPECTED_METRICS.items():
        metric = actual[name]
        for field in ("capability", "requirement", "type", "unit"):
            if metric.get(field) != expected[field]:
                fail(
                    f"metrics.vocabulary: {name} {field} was "
                    f"{metric.get(field)!r}, expected {expected[field]!r}"
                )
        description = metric.get("description")
        if not isinstance(description, str) or not description.strip():
            fail(f"metrics.vocabulary: {name} has no description")
        labels = metric.get("labels")
        if not isinstance(labels, list) or any(
            not isinstance(label, str) or not label for label in labels
        ):
            fail(f"metrics.vocabulary: {name} labels must be non-empty strings")
        if len(labels) != len(set(labels)):
            fail(f"metrics.vocabulary: {name} repeats a label")
        if set(labels) != expected["labels"]:
            fail(
                f"metrics.vocabulary: {name} labels were {sorted(labels)!r}, "
                f"expected {sorted(expected['labels'])!r}"
            )
        label_values = metric.get("label_values", {})
        if not isinstance(label_values, dict):
            fail(f"metrics.vocabulary: {name} label_values must be an object")
        if not set(label_values) <= set(labels):
            fail(f"metrics.vocabulary: {name} has label_values for an undeclared label")
        expected_values = expected.get("label_values", {})
        if set(label_values) != set(expected_values):
            fail(
                f"metrics.vocabulary: {name} label_values keys were "
                f"{sorted(label_values)!r}, expected {sorted(expected_values)!r}"
            )
        for label, values in expected_values.items():
            actual_values = label_values[label]
            if not isinstance(actual_values, list) or not actual_values:
                fail(f"metrics.vocabulary: {name} {label} values must be a non-empty list")
            if len(actual_values) != len(set(actual_values)):
                fail(f"metrics.vocabulary: {name} {label} repeats a value")
            if set(actual_values) != set(values):
                fail(
                    f"metrics.vocabulary: {name} {label} values were "
                    f"{actual_values!r}, expected {values!r}"
                )

    return (
        f"canonical vocabulary has {len(actual)} metrics across required "
        "capabilities svc/worker/fn and capability-specific jobs/outbox; "
        "required versus optional metrics, types, units, labels, label values "
        "and label precedence match Sol policy; no runtime emission is claimed"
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
        if fixture["id"] == "metrics.vocabulary":
            try:
                detail = check_metrics_vocabulary(fixture["data"])
                results.append(
                    {"fixture_id": fixture["id"], "status": "pass", "detail": detail}
                )
            except Exception as error:  # noqa: BLE001 - adapter reports the failure as evidence
                results.append(
                    {"fixture_id": fixture["id"], "status": "fail", "detail": str(error)}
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
            "implementation": (
                "sol contract project/apply + Kafka_service.Schema.resolve + "
                "canonical metric vocabulary"
            ),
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
