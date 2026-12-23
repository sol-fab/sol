# Language conformance contract

This directory holds the **normative behavioral contract** shared by Sol's
application languages and the initial language-neutral fixtures that express
it. The ownership boundary, the distinction between normative and diagnostic
records, and the capability status vocabulary are defined in
[ADR 0011](../../../docs/architecture/adr/0011-platform-policy-and-language-adapters.md).
The sequencing is in
[`../language-conformance-plan.md`](../language-conformance-plan.md).

The fixtures are data. Each language/runtime provides a small adapter that
executes the fixtures it claims and reports externally observable behavior.
Sol itself provides an adapter for fixtures owned by the platform. Sharing the
specification does not require sharing test implementation, and the adapter is
allowed to use whatever runtime, process or client primitives the language
already has.

The W1 harness and the first OCaml/TypeScript/Rust core adapters live in
[`internal/conformance/`](../../conformance/README.md). Some fixtures are
explicitly reported as `not_implemented` where a runtime's coverage is still
deferred; the implementation plan tracks the remaining adapter work.

## Three records, not one

| Record | Meaning | May contain current bugs? |
|---|---|---|
| Normative contract | The versioned promise: reference documents, ADRs, framework conventions and these fixtures | No |
| Diagnostic baseline | What an implementation currently does at a revision; captured separately | Yes |
| Conformance result | Pass/fail for one adapter, runtime, capability, environment and revision against the normative fixtures | Failures are reported, not absorbed |

Do not turn a diagnostic baseline into expected behavior. A normative fixture
that current code fails is a conformance failure; changing the fixture to match
the code is a contract change and requires the same review as changing a
documented convention.

The first recorded diagnostic baseline is
[`internal/conformance/baselines/2026-12-22-w1/`](../../conformance/baselines/2026-12-22-w1/README.md).
It is historical evidence at its recorded revision, not part of the normative
contract.

## Authoritative result artifact

The authoritative source of conformance results is the **machine-readable
result document** produced by an adapter run and validated by the harness, not
a hand-maintained capability table. Its schema is
[`result.schema.json`](result.schema.json); the envelope is
`sol-conformance-result/v1`.

A result document records:

- the suite name and version, the canonicalization identifier, the fixture
  revision and a digest of the fixture set;
- the runtime (`language`, `implementation`, `version`, `revision`);
- the adapter id and version;
- the run's layer, generation time and environment;
- one result per fixture in scope: `fixture_id`, `capability`, `layer`, and
  `status` — `pass`, `fail`, `not_implemented`, `not_applicable` or `error` —
  with optional `detail`/`evidence`.

The harness writes one document per adapter and layer (for example
`conformance-results/rust-core.json`). CI publishes those documents as
artifacts. A capability-status view is a derived report over result documents
from named revisions and environments; it is not allowed to contradict them.
This is deliberately only the result schema and provenance — not a hosted
evidence registry.

## Fixture ownership

A fixture may declare `owner`:

- `runtime` (the default) is a behavior every application language runtime
  must report through its own adapter.
- `sol` is platform-owned behavior: only the Sol adapter executes it and its
  result is the conformance evidence.

The Sol adapter's result identifies itself as `runtime.language: "sol"`.
Language adapters must report `not_applicable` for Sol-owned fixtures, and the
Sol adapter must report `not_applicable` for runtime-owned fixtures. The
owning adapter cannot report `not_applicable` for its own fixture. Both the
harness and the verifier enforce this ownership check. `not_applicable` means
"outside this adapter's scope" — it is never the record that a platform-owned
behavior was implemented or passed.

## Metric vocabulary and runtime emission

Metric claims are deliberately separate:

| Fixture | Owner | Claim |
|---|---|---|
| `metrics.vocabulary` | `sol` | The canonical names, types, units, required labels, allowed label values, label precedence, and required versus capability-specific classification |
| `metrics.definitions` | `runtime` | The runtime-exposed metric names, label-value definitions and label helpers for the shared service/worker vocabulary |
| `metrics.emission.svc`, `metrics.emission.worker`, `metrics.emission.fn` | `runtime` | Concrete service, worker and function emission evidence for the required metrics of that capability |

Passing `metrics.vocabulary` does not claim that any runtime emits a metric.
Passing `metrics.definitions` does not claim that a metric family was
registered or emitted. Emission evidence is capability-specific and may be
`not_implemented` where core infrastructure cannot exercise the path; that is
an evidence gap, not a change to the vocabulary. The `jobs` and `outbox`
metrics are capability-specific vocabulary definitions and are not required by
the current service/worker/function emission fixtures. Optional metrics such
as `sol_worker_assigned_partitions` never become required by these fixtures.

The same `not_implemented` status can cover different levels of evidence. A
runtime may have exercised some required families, may have only definition
and label-helper evidence, or may have no evidence for that path. The result
detail and the recorded baselines preserve which level was exercised; the
coarse status must not be read as equivalence between them.

The vocabulary owns metric semantics, not collection or routing. Label ordering,
metric-family ordering, help text and Prometheus exposition formatting are not
normative. Label names, label values, label precedence and metric shape are.

The fixture digest is over a versioned canonicalization, identified by
`suite.canonicalization` (`sol-canonical-json/v1`). The digest is SHA-256 over
the UTF-8 bytes of the canonical JSON of
`{"files": [{"path": "<name>", "document": <parsed fixture>}, ...]}`. For
v1:

- file names and object keys are sorted by Unicode code point; arrays keep
  their order;
- there is no insignificant whitespace; the separators are `,` and `:`;
- strings are UTF-8 without a BOM. `"` and `\` are escaped as `\"` and `\\`;
  backspace, form feed, newline, carriage return and tab are `\b`, `\f`, `\n`,
  `\r`, `\t`; other U+0000–U+001F characters are `\u00xx` with lowercase hex.
  All other characters are emitted directly as UTF-8. Duplicate object keys
  and surrogate code points are rejected;
- numbers are restricted to signed 64-bit integers and are serialized in
  decimal with no leading zeros, exponent or fractional form; negative zero
  normalizes to `0`. Fixture files may not contain floats.

The canonicalization identifier is part of the evidence contract. Changing
one of these rules requires a new identifier; old results retain the
identifier under which they were produced. An independent consumer can
recompute the digest from the fixture set at `suite.fixtures_revision` with:

```bash
python3 internal/conformance/verify.py \
  --result conformance-results/rust-core.json \
  --fixtures internal/specs/conformance/fixtures
```

The verifier checks the digest, the scoped fixture set, each result's
capability/layer/status, the canonicalization identifier and the summary. CI
names artifacts by run and attempt and passes the same identity in `run.id`,
so a published result is distinguishable and is never overwritten by a later
fixture revision.

The digest establishes **integrity and fixture correspondence**, not
authenticity: anyone with the fixture set and a conforming adapter can produce
a valid result. Current authenticity comes from the CI run identity and
repository/runner provenance. If results are consumed outside that trust
boundary, they should be signed or obtained through a trusted store; absence
of a signature is intentional in this increment.

`not_implemented` and `not_applicable` are explicit, non-silent outcomes.
`fail` is a conformance failure and `error` is an adapter/harness failure; both
make the run non-zero. An adapter must report every fixture in scope; an
omitted fixture is an error, not an implicit skip.

## Fixture format

Every file under `fixtures/` is JSON with this envelope:

```json
{
  "suite": "sol-conformance",
  "version": 1,
  "capability": "lifecycle",
  "normative_sources": ["docs/reference/runtime.md"],
  "fixtures": [
    {
      "id": "svc.built_in_endpoints",
      "summary": "A -svc serves its built-in endpoints.",
      "layer": "core",
      "data": {}
    }
  ]
}
```

- `version` is the fixture-format and contract version. Changing the meaning
  of an existing fixture is a contract change.
- `capability` names the contract area, not a language.
- `normative_sources` lists the authoritative documents the fixture
  interprets. A fixture must not contradict its sources.
- `id` is globally unique and stable. Adapters may dispatch on it.
- `layer` is one of:
  - `core` — runnable locally or in CI without external infrastructure;
  - `broker` — requires a Kafka/Redpanda-compatible broker and schema registry;
  - `cluster` — requires a Kubernetes cluster;
  - `cloud` — requires a cloud target and belongs to qualification, not ordinary
    development.
- `owner` is optional and defaults to `runtime`. `sol` marks a platform-owned
  fixture that only the Sol adapter executes; language adapters report it as
  `not_applicable`. Ownership is independent of the status vocabulary.
- `data` is capability-specific input and expected observables. The adapter
  interprets `data` for the fixture's `id`; it does not need to implement a
  universal scripting language.
- Fixture JSON numbers are signed 64-bit integers. Floats, exponents,
  duplicate object keys and surrogate code points are rejected, so the
  canonical digest has no implementation-specific numeric or Unicode
  ambiguity.

`internal/ci/check_conformance_fixtures.py` validates this envelope, unique
fixture ids, layers and normative-source links. It is structural validation,
not behavioral conformance.

Adapters may allocate free ports and substitute them through environment
variables. Where a fixture names `$PORT`, `$METRICS_PORT` or another
`$…` value, the adapter supplies a free/current test value; the substituted
value is not part of the assertion unless the fixture says so.

`given` and `expect` are the common shape inside `data` for deterministic
vectors. Scenario fixtures use `steps` and a small vocabulary of actions
(`http_request`, `send_signal`, `wait_exit`, `await_event`, and so on); the
per-capability adapter owns the exact execution of those actions. Do not put
language-specific API names in a fixture.

## Initial coverage

| File | Capability | Layer | Initial scope |
|---|---|---|---|
| [`fixtures/lifecycle.json`](fixtures/lifecycle.json) | `lifecycle` | core + broker | `-svc` endpoints/readiness/shutdown, `-worker` health/assignment readiness, `-fn` exit codes |
| [`fixtures/kafka.json`](fixtures/kafka.json) | `kafka` | core + broker | Confluent wire format, canonical DLQ names/headers, worker outcome vocabulary, decode-error routing |
| [`fixtures/contract-projection.json`](fixtures/contract-projection.json) | `contract-projection` | core | Event declaration → projection object; subject naming, registration order and runtime read-only policy are owned by Sol |
| [`fixtures/identity-telemetry.json`](fixtures/identity-telemetry.json) | `identity-telemetry` | core | `SOL_*` identity labels and precedence, the canonical metric vocabulary, runtime metric definitions/emission by capability, route labels, W3C `traceparent` |

The initial set deliberately does not include:

- workload-identity security vectors (the validation contract and vector set
  come first);
- full Loki/Tempo/OTLP export behavior (the collector boundary is a measured
  decision in the implementation plan);
- `sol-jobs`/`sol-outbox` state transitions (their canonical SQL contract is a
  separate increment);
- cloud/qualification scenarios beyond the `layer` vocabulary.

## Changing the suite

1. Change the normative document or ADR first when the contract changes.
2. Update the fixture and, if needed, the capability scope in this README.
3. Record diagnostic-baseline and conformance results separately.
4. A fixture may be added before an adapter exists; it becomes part of the
   contract the adapter must satisfy.

The suite is the behavioral evidence for **Supported** status under ADR 0011.
It is not a replacement for production-profile qualification.
