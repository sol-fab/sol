# Language conformance and platform-policy implementation plan

**Status:** active plan
**Date:** 2026-12-22
**Authority:** [ADR 0013](../../docs/architecture/adr/0013-platform-policy-and-language-adapters.md)
defines ownership, normative/diagnostic/conformance records and the capability
status vocabulary. The initial norm is
[`conformance/README.md`](conformance/README.md).

This plan exists to close the platform-policy gaps exposed by adding Rust
without turning Rust support into a prerequisite for a platform rewrite. Each
increment is independently reviewable. Rust runtime work may proceed in
parallel and must not wait for the platform increments to finish.

## Rules that apply to every increment

- One authoritative implementation of a policy. A language package may provide
  an adapter, not a second copy.
- The normative contract is the independent variable. A fixture is not changed
  to make an implementation pass; a contract change is its own decision.
- Existing behavior is captured as a diagnostic baseline, not promoted to
  expected behavior. Known bugs stay visible as conformance failures.
- Core conformance runs without cloud infrastructure. Broker, cluster and
  cloud layers are additional qualification, not a prerequisite for ordinary
  runtime development.
- Every increment states its exit criteria and the status it establishes. No
  increment declares a language "Supported" from implementation presence.

## Workstream W0 — documentation (this change)

Deliver:

- ADR 0013: ownership boundary, language-multiplication invariant,
  normative/diagnostic/conformance distinction and capability status
  vocabulary.
- The conformance specification and initial fixtures under
  `internal/specs/conformance/`.
- Structural validation of the fixtures
  (`internal/ci/check_conformance_fixtures.py`): unique ids, valid layers and
  resolving normative-source links. It does not execute behavior.
- This implementation plan.
- Cross-references in the framework conventions, README, compatibility and
  language inventories.

Exit criteria (full W1; W1a has not yet met the separate-baseline criterion):

- The terminology is unambiguous: "first-class language" is contract
  membership; capability status is Experimental / Supported /
  Production-qualified.
- The fixtures exist as data and declare their normative source.
- No behavior change is smuggled into the documentation increment.

## Workstream W1 — conformance harness and diagnostic baseline

Purpose: make behavior comparable across languages before moving shared policy.

Increments:

1. Define the adapter contract and result format (adapter/runtime identity,
   capability, environment, revision, per-fixture pass/fail).
2. Implement core adapters for OCaml and TypeScript first, since they are the
   current diagnostic baseline. Execute lifecycle (core subset), Kafka
   wire/DLQ/header vectors, contract projection and identity/telemetry
   vectors.
3. Record the diagnostic baseline separately from the normative results.
   Existing divergences become named failures, not fixtures.
4. Add the Rust adapter as part of Rust runtime work; it may report failures
   while the platform increments are still open.

**W1a delivered:** the result schema
([`conformance/result.schema.json`](conformance/result.schema.json)), the
small fixture loader/runner under [`internal/conformance/`](../../internal/conformance/README.md),
core adapters for OCaml, TypeScript and Rust, and CI steps that run the core
layer and publish `conformance-results/<language>-core.json` artifacts. The
fixture digest is over a versioned canonicalization and an independent verifier
([`internal/conformance/verify.py`](../../internal/conformance/verify.py))
recomputes it against a supplied fixture set. The evidence contract
distinguishes integrity/fixture correspondence from producer authenticity;
canonicalization v1 is explicitly identified in the result, fixture numbers are
signed 64-bit integers, and duplicate keys/surrogate code points are rejected.
The adapters report `not_implemented` explicitly where coverage is deferred.
Registration and the canonical metric vocabulary later became Sol-owned
contracts; runtime metric definitions and per-capability emission are separate
runtime-owned claims.

The diagnostic baseline is recorded at
[`internal/conformance/baselines/2026-12-22-w1/`](../../internal/conformance/baselines/2026-12-22-w1/README.md).
It was generated from the clean W1 revision
`c376949dc9b369faf5e898dd842dcceaf550aaa4`; the core fixture set is archived
alongside the result documents so historical results stay independently
verifiable.

**Still open in W1:** broker/cluster-layer adapters; TypeScript `-fn` runtime
conformance coverage; and runtime metric definition/emission evidence where the core suite cannot
exercise a path. The canonical metric vocabulary itself is closed at the
platform level and is not an open runtime gap. The Rust adapter still reports
`contract.projection.v1` as not implemented; the language-neutral projection
is now Sol-owned and covered by the Sol contract-projection test (W2).

The first core run surfaced a real conformance failure in the published
TypeScript package: `trace.traceparent` accepted an all-zero trace id, where
the normative W3C fixture requires rejection. That package defect is fixed in
`@sol-fab/obs@0.5.0`, which also exposes `injectTraceparent`; the TypeScript
adapter now exercises both. The targeted rerun is recorded at
[`internal/conformance/baselines/2026-12-23-w1-typescript-trace/`](../../internal/conformance/baselines/2026-12-23-w1-typescript-trace/README.md),
where `trace.traceparent` and `trace.injection_replaces_existing` pass. The
[`2026-12-22-w1` diagnostic baseline](../../internal/conformance/baselines/2026-12-22-w1/README.md)
remains historical and is not edited. `@sol-fab/kafka@0.5.3` now declares
`@sol-fab/obs ^0.5.0`; its release tests reject a stale 0.4.x copy and prove
the consume path uses the fixed parser. Sol's adapter, demo and TypeScript
templates now pin the 0.5 line, and the drift guardrail enforces a 0.5.0
observability floor. The post-adoption TypeScript rerun is recorded at
[`internal/conformance/baselines/2026-12-23-w1-typescript-trace-kafka/`](../../internal/conformance/baselines/2026-12-23-w1-typescript-trace-kafka/README.md).

W1 now models fixture ownership explicitly. `contract.subject_and_registration`
declares `owner: sol`; the language adapters report it as `not_applicable`
rather than `not_implemented`, and the Sol adapter (`runtime.language: "sol"`)
owns the result. The Sol adapter exercises production `sol contract project` /
`apply` plus the read-only `Kafka_service.Schema.resolve` path; the harness and
verifier reject a language adapter claiming a Sol-owned pass. The current
four-adapter core baseline is at
[`internal/conformance/baselines/2026-12-23-w1-platform-registration/`](../../internal/conformance/baselines/2026-12-23-w1-platform-registration/README.md).
The earlier baselines remain historical.

The metric vocabulary is now a separate Sol-owned contract. The Sol adapter
validates `metrics.vocabulary` as the cross-language definition of names,
types, units, required labels, label values, label precedence, and required
versus capability-specific classification; language adapters report it as
`not_applicable`. A passing vocabulary result does not claim runtime
emission. Runtime evidence is split into `metrics.definitions` (runtime-exposed
names, label-value definitions and label helpers for the shared
service/worker vocabulary) and `metrics.emission.svc`,
`metrics.emission.worker` and `metrics.emission.fn` (concrete capability
emission). The jobs/outbox metrics are capability-specific vocabulary
definitions; the optional `sol_worker_assigned_partitions` gauge is never
required by the service/worker/function emission fixtures. Metric label
ordering, family ordering, help text and Prometheus exposition formatting are
not normative.

The metric baseline is at
[`internal/conformance/baselines/2026-12-23-w1-metrics-vocabulary/`](../../internal/conformance/baselines/2026-12-23-w1-metrics-vocabulary/README.md).
The Sol adapter passes the vocabulary fixture without claiming emission. The
new service emission probes found and corrected the Rust service's raw-path
and raw-method labels, and the TypeScript service template now uses the
`httpMethodLabel` helper. Runtime emission evidence remains intentionally
partial: TypeScript reports the service, worker and function emission
fixtures as not implemented because the published packages own names/helpers
rather than emission and the generated templates need their application
runtime; Rust reports worker emission as not implemented without the
broker-backed lifecycle; OCaml reports definition and worker emission as not
implemented because the existing test seam cannot exercise
`sol_worker_decode_errors_total`. The canonical vocabulary remains valid and
independent of those runtime gaps.

**W1 platform-policy status:** the platform-policy portion of W1 is complete:
fixture ownership, Sol-owned contract registration and the canonical metric
vocabulary are established and evidenced. The remaining W1 entries are runtime
or infrastructure claims and do not reopen that platform policy:

- OCaml worker has partial emission evidence from `Worker.For_testing`
  (`sol_worker_messages_total` for all three statuses and
  `sol_worker_message_duration_seconds`), but not the broker-backed
  `sol_worker_decode_errors_total` path.
- Rust worker has definition evidence only; it has no broker-independent
  worker emission evidence.
- TypeScript service and worker have definition and label-helper evidence
  only; handler emission is not established. The TypeScript `-fn` package and
  template now exist, but this W1 core adapter does not yet exercise its
  exit-code lifecycle.
- TypeScript `-fn` conformance coverage, Rust `contract.projection.v1`, and
  the broker/cluster adapters remain open.

W3 remains held until the remaining W1 gaps are classified as blockers or as
capability-qualification work.

Exit criteria:

- The core suite runs locally and in CI without cloud infrastructure.
- Each failure identifies capability, fixture ID and runtime revision.
- The diagnostic baseline and normative result are separate artifacts.
- A contract change updates the normative source and fixture together.
- The metric vocabulary is Sol-owned and semantically validated; runtime
  definition and per-capability emission are separate claims with explicit
  evidence gaps.

Explicit non-goals: a universal test language, framework-specific APIs in
fixtures, or requiring every runtime to pass before the suite can land.

## Workstream W2 — Sol-owned contract reconciliation

Purpose: remove the requirement that every application language provide a
registration executable.

Increments:

1. Make the language-neutral contract projection available to Sol without
   executing application code. Use the declared event facts/projection as
   the authority and remove any conflict with app-bundled schema declarations.
2. Give the deployment lifecycle one Sol-owned reconciliation path for both
   local and in-cluster execution. Reuse existing release/deployment
   machinery or a Sol-owned image where appropriate; a new named binary is not
   required by the decision.
3. Reconcile one workspace/mixed-language contract step, not one process per
   language.
4. Remove the per-language `contract/run` requirement and the image-installed
   contract binary from generated application images. Pre-alpha has no
   compatibility shim to preserve.
5. Update `sol plan`, `sol local deploy` and `sol deploy` evidence and
   documentation.

**W2 delivered:** Sol now derives the language-neutral v1 projection from the
declared events (`sol contract project` / `Sol_cli_contract_projection`),
checks and applies schemas through `sol contract check` / `apply` and the
shared `Kafka_service.Schema.*_schema` APIs, and owns local run/local deploy and
in-destination reconciliation. The in-destination Job runs the Sol runner image
with a ConfigMap projection, once per target rather than once per language.
Generated application images, workspace templates, examples and fixtures no
longer build or install a contract binary. Package-level projection helpers may
remain as library APIs, but they no longer define deployment.

A focused k3d qualification of the in-cluster Job is recorded at
[`internal/qualification/records/2026-12-23-w2-contract-job-local.md`](../qualification/records/2026-12-23-w2-contract-job-local.md).
It verifies projection delivery, registry compatibility and registration,
repeated reconciliation, a rejected incompatible projection with retained Job
evidence, retry, and concurrent reconciliation. It is local behavioral evidence
on plaintext Redpanda, not production qualification.
That qualification closes the local plaintext k3d Job path only; TLS/SASL and
private CA delivery, cloud targets, and full `sol deploy` target orchestration
remain open.

Exit criteria:

- A Rust-only workspace can deploy a worker without a language-specific
  contract runner.
- A mixed-language workspace registers one contract set once.
- Deployment does not need the application's Dune/npm/Cargo toolchain to
  register schemas.
- Existing per-language runners are removed or explicitly scheduled for
  removal in the same follow-up, not kept as a fallback.

Dependency: W1's contract-projection fixture. This workstream is not a
prerequisite for Rust HTTP service or function work.

## Workstream W3 — database-owned jobs/outbox semantics

Purpose: stop independent language implementations of lease, fencing, dedupe
and per-key outbox ordering.

Increments:

1. Define the canonical Postgres schema, migrations, transactional operations
   and invariants for jobs and outbox state transitions.
2. Establish shared Postgres integration tests for claim/lease/fence,
   dedupe, terminal states, per-key ordering and at-least-once publication.
3. Make the language packages thin adapters over the canonical operations.
4. Add the Rust `sol-jobs`/`sol-outbox` adapters after the contract is stable.

The database is authoritative for transactional state and invariants.
Scheduling, polling, backoff policy, transport and application ergonomics stay
in the runtime/SDK. Do not move every operational concern into SQL.

Exit criteria:

- The transition semantics are tested once against Postgres.
- Language adapters cannot reconstruct a different state machine.
- Rust may lack jobs/outbox while the contract is being established; that is a
  recorded capability status, not a reason to block unrelated Rust work.

## Workstream W4 — telemetry and workload-identity boundaries

Purpose: decide the shared platform mechanisms before adding more per-language
implementations.

W4.1 Telemetry (spike first):

- Verify the collector/platform supports the required OTLP signals, preserves
  Sol identity attributes, enforces metric names/labels/cardinality and
  provides the required routing/isolation.
- Decide whether language runtimes emit standard OTLP through the collector
  or keep the existing narrow exporters.
- Record the decision and its production consequences in an ADR.
- The collector is a platform component; its configuration is part of the
  production contract, not an assumed detail.

W4.2 Workload identity:

- Define the validation contract: issuer, audience, allowed signature
  algorithms, key rotation, `kid` miss/refetch, temporal claims, required
  claims and failure statuses.
- Publish shared security vectors for valid, expired, wrong-audience,
  wrong-issuer, untrusted-issuer, wrong-alg, malformed, unknown-`kid`, and
  JWKS-origin cases.
- Choose maintained libraries against that contract; do not choose a crate
  from marketing alone.
- Adapt Rust's workload-identity verifier to the vectors. The current
  `jsonwebtoken` implementation is a provisional adapter, not a settled design.

Exit criteria:

- The collector decision is a recorded spike outcome, or explicitly deferred.
- The workload-identity contract and vectors exist before the Rust adapter is
  changed.
- User-JWT/API-key route auth remains a separate product decision; it is not
  implied by workload identity.

Neither telemetry nor authentication is a prerequisite for W2 or ordinary Rust
runtime work.

## Workstream W5 — Rust conformance and qualification

Purpose: bring Rust to capability status through verified behavior.

Increments:

1. Keep the Rust runtime pieces that are genuinely language-specific — HTTP
   lifecycle, consumer loop, retry, function execution and adapters — moving.
2. Run the Rust adapter against the W1 suite and record capability results
   per environment. Platform-owned capabilities become available through W2,
   W3 and W4 rather than through Rust-specific copies.
3. Establish the local-cluster golden path, then contract registration through
   W2, then broker/cluster qualification, then production-profile evidence.
4. Update Rust capability status only from those results: Experimental until
   conformance passes for the named scope; Supported when it does;
   Production-qualified only with production-profile evidence.

Exit criteria:

- Rust runtime capabilities have conformance results, not just source claims.
- A Rust-only workspace completes deploy → register → run through Sol-owned
  steps.
- Any remaining gap is named in the Rust capability inventory and the status
  is recorded with its scope.

## Parallelism and stopping rules

- W0 is the only prerequisite for starting W1–W5. W1–W5 may overlap.
- Rust runtime work does not wait for W2, W3 or W4. It waits only for the
  specific shared contract it depends on (for example, a Rust jobs crate waits
  for W3; Rust contract registration inherits W2).
- If a workstream begins to expand beyond duplicated policy or the Rust seams,
  stop and split it. This is not a general cleanup of Sol's abstractions.
- A failed spike is a valid outcome: record it, keep the existing mechanism
  where it meets the contract, and name the remaining risk.
- "Supported" and "Production-qualified" are assigned only from evidence in
  the conformance results and qualification records.

## Review checklist

For a proposed change, ask:

1. Is this platform policy, a database invariant, collector routing, or
   language-specific runtime behavior?
2. Where is the authoritative implementation, and is there exactly one?
3. Does another language now need a copy of the policy?
4. Is the behavior expressed by a normative fixture or vector?
5. Does this change a status, and what evidence supports it?
