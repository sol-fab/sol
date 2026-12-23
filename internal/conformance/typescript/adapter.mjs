// Sol conformance adapter for the published TypeScript packages.
//
// This is deliberately a small Node script: it maps the language-neutral
// fixture data onto the published @sol-fab/* APIs, runs a minimal lifecycle
// probe for the service fixtures, and writes the raw adapter result for the
// Python harness.

import { createHash } from "node:crypto";
import { spawn } from "node:child_process";
import fs from "node:fs/promises";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { Registry } from "@prometheus-io/client";
import {
  decodeFailureHeaders,
  decodeWire,
  dlqTopicName,
  encodeWire,
  contractProjection,
} from "@sol-fab/kafka";
import {
  extractTraceparent,
  injectTraceparent,
  resourceAttributes,
  routeLabel,
  workloadIdentity,
} from "@sol-fab/obs";
import * as obs from "@sol-fab/obs";
import { runService } from "@sol-fab/svc";

const ADAPTER_PATH = fileURLToPath(import.meta.url);
const DIRECTORY = path.dirname(ADAPTER_PATH);
const ADAPTER_ID = "typescript-conformance";
const ADAPTER_VERSION = "1";

const mode = process.argv[2];
if (mode === "--probe-svc") {
  await probeSvc();
} else if (mode === "--probe-fn") {
  // The W1 adapter does not implement a TypeScript -fn lifecycle probe.
  process.exit(1);
} else {
  await main();
}

function fail(message) {
  throw new Error(message);
}

function sortedEntries(object) {
  return Object.fromEntries(Object.entries(object).sort(([a], [b]) => a.localeCompare(b)));
}

function expectSame(actual, expected, what) {
  const left = JSON.stringify(sortedEntries(actual));
  const right = JSON.stringify(sortedEntries(expected));
  if (left !== right) {
    fail(`${what}: ${left} != ${right}`);
  }
}

async function freePort() {
  return await new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address !== null ? address.port : 0;
      server.close((error) => (error ? reject(error) : resolve(port)));
    });
  });
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitForHttp(url, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  let last = null;
  while (Date.now() < deadline) {
    try {
      return await fetch(url, { signal: AbortSignal.timeout(1000) });
    } catch (error) {
      last = error;
      await sleep(50);
    }
  }
  fail(`timed out waiting for ${url}: ${String(last)}`);
}

function spawnProbe(port) {
  const env = { ...process.env, PORT: String(port) };
  for (const name of ["LOKI_URL", "TEMPO_URL", "PUSHGATEWAY_URL"]) {
    delete env[name];
  }
  return spawn(process.execPath, [ADAPTER_PATH, "--probe-svc"], {
    env,
    stdio: "ignore",
  });
}

function waitForExit(child, timeoutMs) {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(value);
    };
    const timer = setTimeout(() => finish({ timedOut: true }), timeoutMs);
    child.once("exit", (code, signal) => finish({ code, signal }));
    child.once("error", (error) => finish({ error }));
  });
}

async function stopChild(child, timeoutMs = 10000) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  child.kill("SIGTERM");
  const result = await waitForExit(child, timeoutMs);
  if (result.timedOut) {
    child.kill("SIGKILL");
    await waitForExit(child, 2000);
  }
}

async function probeSvc() {
  const port = Number.parseInt(process.env.PORT ?? "8080", 10);
  const registry = new Registry();
  let lifecycle;

  const server = http.createServer(async (request, response) => {
    const pathname = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
    if (pathname === "/healthz") {
      response.writeHead(200, { "content-type": "text/plain" });
      response.end("ok");
      return;
    }
    if (pathname === "/readyz") {
      const ready = lifecycle?.isReady() ?? true;
      response.writeHead(ready ? 200 : 503, { "content-type": "text/plain" });
      response.end(ready ? "ready" : "shutting down");
      return;
    }
    if (pathname === "/metrics") {
      const body = await registry.metrics();
      response.writeHead(200, { "content-type": registry.contentType });
      response.end(body);
      return;
    }
    response.writeHead(404);
    response.end("not found");
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "0.0.0.0", resolve);
  });
  lifecycle = runService({
    drain: () =>
      new Promise((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()));
        server.closeIdleConnections?.();
      }),
  });
}

async function svcBuiltInEndpoints() {
  const port = await freePort();
  const child = spawnProbe(port);
  const base = `http://127.0.0.1:${port}`;
  try {
    await waitForHttp(`${base}/healthz`, 10000);
    for (const pathname of ["/healthz", "/readyz"]) {
      const response = await fetch(`${base}${pathname}`, {
        signal: AbortSignal.timeout(2000),
      });
      if (response.status !== 200) {
        fail(`${pathname} returned ${response.status}, expected 200`);
      }
    }
    const metrics = await fetch(`${base}/metrics`, {
      signal: AbortSignal.timeout(2000),
    });
    const contentType = metrics.headers.get("content-type") ?? "";
    if (metrics.status !== 200 || !contentType.startsWith("text/plain; version=0.0.4")) {
      fail(`/metrics returned ${metrics.status} with content-type ${contentType}`);
    }
    return "built-in endpoints are healthy";
  } finally {
    await stopChild(child);
  }
}

async function svcSigtermReadinessAndShutdown() {
  const port = await freePort();
  const child = spawnProbe(port);
  const base = `http://127.0.0.1:${port}`;
  try {
    await waitForHttp(`${base}/healthz`, 10000);
    child.kill("SIGTERM");
    const response = await waitForHttp(`${base}/readyz`, 900);
    if (response.status !== 503) {
      fail(`/readyz after SIGTERM returned ${response.status}, expected 503`);
    }
    const exit = await waitForExit(child, 40000);
    if (exit.timedOut || exit.code !== 0) {
      fail(`svc probe did not exit 0 after SIGTERM: ${JSON.stringify(exit)}`);
    }
    return "SIGTERM turns readiness to 503 and the process exits 0";
  } finally {
    await stopChild(child);
  }
}

async function loadFixtures(directory) {
  const names = (await fs.readdir(directory)).filter((name) => name.endsWith(".json")).sort();
  const fixtures = [];
  for (const name of names) {
    const document = JSON.parse(await fs.readFile(path.join(directory, name), "utf8"));
    for (const fixture of document.fixtures) {
      fixtures.push({
        fixture_id: fixture.id,
        layer: fixture.layer,
        owner: fixture.owner ?? "runtime",
        data: fixture.data,
      });
    }
  }
  return fixtures;
}

function kafkaWireRoundTrip(data) {
  for (const entry of data.cases) {
    const parsed = JSON.parse(entry.json);
    const frame = encodeWire(entry.schema_id, parsed);
    if (frame.toString("hex") !== entry.frame_hex) {
      fail(`schema ${entry.schema_id}: encoded frame differs`);
    }
    const decoded = decodeWire(Buffer.from(entry.frame_hex, "hex"));
    if (
      decoded.schemaId !== entry.schema_id ||
      JSON.stringify(decoded.json) !== JSON.stringify(parsed)
    ) {
      fail(`schema ${entry.schema_id}: round trip differs`);
    }
  }
  return "all wire fixtures round-trip";
}

function kafkaWireInvalidFrames(data) {
  for (const entry of data.cases) {
    let thrown = null;
    try {
      decodeWire(Buffer.from(entry.bytes_hex, "hex"));
    } catch (error) {
      thrown = error;
    }
    if (thrown === null) {
      fail(`frame ${entry.bytes_hex} was accepted`);
    }
    if (
      !String(thrown.message).toLowerCase().includes(entry.error_contains.toLowerCase())
    ) {
      fail(`frame error ${thrown.message} does not contain ${entry.error_contains}`);
    }
  }
  return "invalid frames are rejected";
}

function kafkaDlqCanonicalGroup(data) {
  for (const entry of data.cases) {
    const actual = dlqTopicName(entry.source, entry.group_id);
    if (actual !== entry.dlq_topic) {
      fail(`DLQ for ${entry.source}/${entry.group_id} was ${actual}, expected ${entry.dlq_topic}`);
    }
  }
  return "canonical DLQ names match";
}

function kafkaDlqHeaders(data) {
  const actual = decodeFailureHeaders({
    originalHeaders: data.given.original_headers,
    decodeError: data.given.decode_error,
    groupId: data.given.group_id,
  });
  for (const [name, expected] of Object.entries(data.expect.header_values)) {
    if (actual[name] !== expected) {
      fail(`DLQ header ${name} was ${actual[name]}, expected ${expected}`);
    }
  }
  return "DLQ headers match";
}

function contractProjectionFixture(data) {
  const events = data.given.events.map((event) => ({
    module: event.module,
    contract: {
      name: event.topic,
      partitions: event.partitions,
      schema: event.schema,
    },
  }));
  const actual = contractProjection(events);
  const expected = data.expect.projection;
  if (actual.version !== expected.version) {
    fail(`projection version ${actual.version} != ${expected.version}`);
  }
  if (JSON.stringify(actual.events) !== JSON.stringify(expected.events)) {
    fail(`projection events differ: ${JSON.stringify(actual.events)}`);
  }
  return "projection v1 matches";
}

function identityProjectedLabels(data) {
  const actual = workloadIdentity(data.given.env);
  expectSame(actual, data.expect.labels, "identity labels");
  return "all six identity labels are present";
}

function identityServicePrecedence(data) {
  const actual = workloadIdentity(data.given.env).service;
  if (actual !== data.expect.service) {
    fail(`service was ${actual}, expected ${data.expect.service}`);
  }
  const resource = resourceAttributes(
    data.given.fallback_service,
    {},
    data.given.env,
  );
  if (resource["service.name"] !== data.expect.service) {
    fail(`resource service.name was ${resource["service.name"]}`);
  }
  return "SOL_SERVICE wins over the fallback";
}

function identityEnvAbsent(data) {
  const actual = workloadIdentity(data.given.env);
  expectSame(actual, data.expect.labels, "identity labels without SOL_ENV");
  if ("env" in actual) {
    fail("env label is present without SOL_ENV");
  }
  return "SOL_ENV is absent when no target resolves";
}

function expectStringSet(actual, expected, what) {
  const left = JSON.stringify([...actual].sort());
  const right = JSON.stringify([...expected].sort());
  if (left !== right) {
    fail(`${what}: ${left} != ${right}`);
  }
}

function requiredMetricsForCapabilities(vocabulary, capabilities, requirement) {
  const metrics = vocabulary?.metrics;
  if (!Array.isArray(metrics)) {
    fail("metrics.vocabulary has no metrics array");
  }
  return metrics.filter(
    (metric) =>
      capabilities.includes(metric.capability) && metric.requirement === requirement,
  );
}

function declarationUnion(source, name) {
  const expression = new RegExp(`export\\s+type\\s+${name}\\s*=\\s*([^;]+);`, "m");
  const match = expression.exec(source);
  if (!match) {
    fail(`@sol-fab/obs declaration for ${name} was not found`);
  }
  return [...match[1].matchAll(/"([^"]+)"/g)].map((item) => item[1]);
}

async function metricsDefinitions(data, vocabulary) {
  if (data.vocabulary_fixture !== "metrics.vocabulary") {
    fail(`fixture references vocabulary ${data.vocabulary_fixture}`);
  }
  if (!Array.isArray(data.capabilities)) {
    fail("metrics.definitions has no capabilities array");
  }
  if (!["required", "optional"].includes(data.metric_requirement)) {
    fail(`metrics.definitions has unexpected metric_requirement ${data.metric_requirement}`);
  }
  const required = requiredMetricsForCapabilities(
    vocabulary,
    data.capabilities,
    data.metric_requirement,
  );
  if (required.length === 0) {
    fail("metrics.definitions selected no metric definitions");
  }
  const exportedStrings = new Set(
    Object.values(obs).filter((value) => typeof value === "string"),
  );
  for (const metric of required) {
    if (!exportedStrings.has(metric.name)) {
      fail(`@sol-fab/obs does not export metric name ${metric.name}`);
    }
  }

  const helpers = vocabulary.label_helpers;
  if (!helpers || !helpers.method || !helpers.route || !helpers.status_class) {
    fail("metrics.vocabulary has incomplete label_helpers");
  }
  const declarations = await fs.readFile(
    path.join(DIRECTORY, "node_modules", "@sol-fab", "obs", "dist", "metrics.d.ts"),
    "utf8",
  );
  expectStringSet(
    declarationUnion(declarations, "HttpMethod"),
    helpers.method.values,
    "HttpMethod declaration",
  );
  for (const value of helpers.method.values) {
    if (obs.httpMethodLabel(value) !== value) {
      fail(`httpMethodLabel(${JSON.stringify(value)}) was ${obs.httpMethodLabel(value)}`);
    }
  }
  if (obs.httpMethodLabel("BREW") !== helpers.method.fallback) {
    fail(`httpMethodLabel fallback was ${obs.httpMethodLabel("BREW")}`);
  }
  if (obs.routeLabel(undefined) !== helpers.route.fallback) {
    fail(`routeLabel fallback was ${obs.routeLabel(undefined)}`);
  }
  if (obs.UNMATCHED_ROUTE !== helpers.route.fallback) {
    fail(`UNMATCHED_ROUTE was ${obs.UNMATCHED_ROUTE}`);
  }
  expectStringSet(
    [200, 302, 404, 503].map((status) => obs.statusClassOf(status)),
    helpers.status_class.values,
    "statusClassOf values",
  );

  const workerMetric = required.find((metric) => metric.name === "sol_worker_messages_total");
  const workerStatuses = workerMetric?.label_values?.status;
  if (!Array.isArray(workerStatuses)) {
    fail("sol_worker_messages_total has no status label value definition");
  }
  expectStringSet(
    declarationUnion(declarations, "WorkerMessageStatus"),
    workerStatuses,
    "WorkerMessageStatus declaration",
  );

  return (
    "exported metric names, HttpMethod/WorkerMessageStatus declarations, and " +
    "method/route/status-class helpers match the canonical service/worker " +
    "vocabulary; no metric-family emission is claimed"
  );
}

function metricsRouteLabel(data) {
  for (const entry of data.cases) {
    const actual = routeLabel(entry.route);
    if (actual !== entry.label) {
      fail(`route label for ${entry.route} was ${actual}`);
    }
  }
  return "route labels match";
}

function traceTraceparent(data) {
  for (const entry of data.valid) {
    const actual = extractTraceparent(entry.value);
    if (actual === undefined) {
      fail(`traceparent ${entry.value} was not parsed`);
    }
    if (
      actual.traceId !== entry.trace_id ||
      actual.spanId !== entry.span_id ||
      actual.traceFlags.toString(16).padStart(2, "0") !== entry.flags
    ) {
      fail(`traceparent ${entry.value} parsed to different fields`);
    }
  }
  for (const entry of data.invalid) {
    if (extractTraceparent(entry) !== undefined) {
      fail(`invalid traceparent ${entry} was accepted`);
    }
  }
  return "traceparent parse matches";
}

function traceInjectionReplacesExisting(data) {
  const injected = injectTraceparent(data.given.headers, data.given.traceparent);
  const traceparents = injected.filter(([name]) => name.toLowerCase() === "traceparent");
  if (traceparents.length !== data.expect.traceparent_count) {
    fail(
      `traceparent header count was ${traceparents.length}, expected ${data.expect.traceparent_count}`,
    );
  }
  if (traceparents[0][1] !== data.given.traceparent) {
    fail(`traceparent header was ${traceparents[0][1]}`);
  }
  const other = injected.find(([name]) => name === "x-other");
  if (!other || other[1] !== data.expect["x-other"]) {
    fail("x-other header was not preserved");
  }
  return "traceparent is injected exactly once";
}

async function main() {
  const fixturesDir = process.env.SOL_CONFORMANCE_FIXTURES_DIR ?? "";
  const layer = process.env.SOL_CONFORMANCE_LAYER ?? "core";
  const out = process.env.SOL_CONFORMANCE_OUT;
  if (!fixturesDir || !out) {
    fail("SOL_CONFORMANCE_FIXTURES_DIR and SOL_CONFORMANCE_OUT are required");
  }
  const allFixtures = await loadFixtures(fixturesDir);
  const vocabulary = allFixtures.find(
    (fixture) => fixture.fixture_id === "metrics.vocabulary",
  )?.data;
  if (!vocabulary) {
    fail("metrics.vocabulary fixture is missing");
  }
  const fixtures = allFixtures.filter((fixture) => fixture.layer === layer);
  const results = [];
  for (const fixture of fixtures) {
    if (fixture.owner !== "runtime") {
      results.push({
        fixture_id: fixture.fixture_id,
        status: "not_applicable",
        detail: "the fixture is owned by Sol; see the Sol conformance result",
      });
      continue;
    }
    if (fixture.layer !== "core") {
      results.push({
        fixture_id: fixture.fixture_id,
        status: "not_implemented",
        detail: "the TypeScript adapter currently implements the core layer only",
      });
      continue;
    }
    if (fixture.fixture_id.startsWith("metrics.emission.")) {
      const capability = fixture.data?.capability ?? "unknown";
      const detail =
        capability === "fn"
          ? "the published @sol-fab/fn package owns metrics/helpers, not handler emission; handler execution requires the generated function runtime and is not exercised in this core adapter"
          : "published @sol-fab/svc and @sol-fab/worker own metric names and helpers, not emission; the generated application templates' metric modules are loadable, but handler emission requires their Fastify/Kafka application runtime and is not executable in this core adapter; helper/definition probes do not establish emission";
      results.push({
        fixture_id: fixture.fixture_id,
        status: "not_implemented",
        detail,
      });
      continue;
    }
    let status = "not_implemented";
    let detail = "no TypeScript adapter for this fixture";
    try {
      let checked;
      switch (fixture.fixture_id) {
        case "svc.built_in_endpoints":
          checked = svcBuiltInEndpoints();
          break;
        case "svc.sigterm_readiness_and_shutdown":
          checked = svcSigtermReadinessAndShutdown();
          break;
        case "fn.exit_codes":
          checked = Promise.resolve(
            fail(
              "the W1 TypeScript adapter does not yet exercise the @sol-fab/fn exit-code lifecycle",
            ),
          );
          break;
        case "kafka.wire_format.round_trip":
          checked = Promise.resolve(kafkaWireRoundTrip(fixture.data));
          break;
        case "kafka.wire_format.invalid_frames":
          checked = Promise.resolve(kafkaWireInvalidFrames(fixture.data));
          break;
        case "kafka.dlq.canonical_group":
          checked = Promise.resolve(kafkaDlqCanonicalGroup(fixture.data));
          break;
        case "kafka.dlq.decode_failure_headers":
          checked = Promise.resolve(kafkaDlqHeaders(fixture.data));
          break;
        case "contract.projection.v1":
          checked = Promise.resolve(contractProjectionFixture(fixture.data));
          break;
        case "contract.subject_and_registration":
          checked = Promise.resolve(
            fail("registration order is exercised with a registry by the Sol-owned contract step"),
          );
          break;
        case "identity.projected_labels":
          checked = Promise.resolve(identityProjectedLabels(fixture.data));
          break;
        case "identity.service_precedence":
          checked = Promise.resolve(identityServicePrecedence(fixture.data));
          break;
        case "identity.env_absent":
          checked = Promise.resolve(identityEnvAbsent(fixture.data));
          break;
        case "metrics.definitions":
          checked = metricsDefinitions(fixture.data, vocabulary);
          break;
        case "metrics.route_label":
          checked = Promise.resolve(metricsRouteLabel(fixture.data));
          break;
        case "trace.traceparent":
          checked = Promise.resolve(traceTraceparent(fixture.data));
          break;
        case "trace.injection_replaces_existing":
          checked = Promise.resolve(traceInjectionReplacesExisting(fixture.data));
          break;
        default:
          fail(`no TypeScript adapter for fixture ${fixture.fixture_id}`);
      }
      detail = await checked;
      status = "pass";
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (
        fixture.fixture_id === "fn.exit_codes" ||
        fixture.fixture_id === "contract.subject_and_registration"
      ) {
        status = "not_implemented";
      } else {
        status = "fail";
      }
      detail = message;
    }
    results.push({ fixture_id: fixture.fixture_id, status, detail });
  }

  const packageJson = JSON.parse(await fs.readFile(path.join(DIRECTORY, "package.json"), "utf8"));
  let revision = "unknown";
  try {
    const lock = await fs.readFile(path.join(DIRECTORY, "package-lock.json"));
    revision = `sha256:${createHash("sha256").update(lock).digest("hex")}`;
  } catch {
    revision = "no-package-lock";
  }
  const raw = {
    runtime: {
      language: "typescript",
      implementation: "@sol-fab/kafka, @sol-fab/obs, @sol-fab/svc",
      version: Object.entries(packageJson.dependencies ?? {})
        .map(([name, version]) => `${name}@${version}`)
        .join(", "),
      revision,
    },
    adapter: { id: ADAPTER_ID, version: ADAPTER_VERSION },
    results,
  };
  await fs.writeFile(out, `${JSON.stringify(raw, null, 2)}\n`);
}
