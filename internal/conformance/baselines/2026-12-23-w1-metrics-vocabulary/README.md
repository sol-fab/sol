# W1 core baseline with the Sol-owned metric vocabulary — 2026-12-23

Source revision:
`4d9dae4aeaced043a86e3f7015e1d292978aeb97` (`4d9dae4a`), clean at
generation.

This is the first core baseline after the metric vocabulary became a
Sol-owned contract and runtime metric evidence was split into separate
fixtures. It is a full four-adapter run: OCaml, Rust, TypeScript and the Sol
platform adapter. It supersedes
[`2026-12-23-w1-platform-registration`](../2026-12-23-w1-platform-registration/README.md)
as the current full core snapshot; the earlier baselines remain historical.

## Metric claims

The metric fixture set separates three claims:

- `metrics.vocabulary` is owned by Sol. The Sol adapter validates the
  canonical names, types, units, required labels, label values, label
  precedence, and required versus capability-specific classification. Its
  `pass` does not claim that any runtime emits a metric. Language adapters
  report it as `not_applicable`.
- `metrics.definitions` is runtime-owned. It covers runtime-exposed metric
  names, label-value definitions and label helpers for the shared
  service/worker vocabulary. A `pass` here does not claim metric-family
  registration or emission.
- `metrics.emission.svc`, `metrics.emission.worker` and `metrics.emission.fn`
  are runtime-owned and scoped to a concrete capability. Their statuses
  report what the core adapter actually exercised.

The canonical vocabulary distinguishes required service/worker/function
metrics from capability-specific jobs/outbox metrics and the optional
`sol_worker_assigned_partitions` gauge. Jobs/outbox have no required core
emission fixture in this increment.

## Generation

The full core set was run from the clean revision:

```bash
python3 internal/conformance/run.py --adapter ocaml --layer core \
  --run-id w1-metrics-vocabulary-2026-12-23 --out conformance-results/ocaml-core.json
python3 internal/conformance/run.py --adapter rust --layer core \
  --run-id w1-metrics-vocabulary-2026-12-23 --out conformance-results/rust-core.json
python3 internal/conformance/run.py --adapter typescript --layer core \
  --run-id w1-metrics-vocabulary-2026-12-23 --out conformance-results/typescript-core.json
python3 internal/conformance/run.py --adapter sol --layer core \
  --run-id w1-metrics-vocabulary-2026-12-23 --out conformance-results/sol-core.json
```

The core fixture set at that revision, including the new metric fixtures, is
archived in `fixtures/`. Verify each result against it:

```bash
python3 internal/conformance/verify.py \
  --result internal/conformance/baselines/2026-12-23-w1-metrics-vocabulary/<adapter>-core.json \
  --fixtures internal/conformance/baselines/2026-12-23-w1-metrics-vocabulary/fixtures
```

## Recorded status

| Adapter | pass | fail | not_implemented | not_applicable |
|---|---:|---:|---:|---:|
| OCaml | 16 | 0 | 2 | 2 |
| Rust | 16 | 0 | 2 | 2 |
| TypeScript | 14 | 0 | 4 | 2 |
| Sol | 2 | 0 | 0 | 18 |

Remaining language gaps:

- OCaml: `metrics.definitions` and `metrics.emission.worker`. The existing
  `Worker.For_testing` seam exercises the required messages counter (all three
  statuses) and the duration histogram, but not
  `sol_worker_decode_errors_total`; that family belongs to the broker-backed
  consume decode path. The OCaml framework exposes no separate
  metric-definition API. Its service and function emission fixtures pass.
- Rust: `contract.projection.v1` (existing runtime gap) and
  `metrics.emission.worker` (broker-backed worker lifecycle required).
  `metrics.definitions` and the service/function emission fixtures pass.
- TypeScript: `fn.exit_codes` (existing) and
  `metrics.emission.svc`, `metrics.emission.worker`, `metrics.emission.fn`.
  The published packages own metric names and label helpers, not emission;
  generated application template metric modules are loadable, but handler
  emission needs their Fastify/Kafka application runtime, which is not
  independently runnable in this core adapter. The TypeScript definition
  probes pass.

The Sol adapter owns `contract.subject_and_registration` and
`metrics.vocabulary`; both pass. Its other 18 core entries are
`not_applicable` because those fixtures are owned by language runtimes.

## Implementation notes

The new service emission probes exercise an unmatched route and an unknown
HTTP method. They established the canonical `unmatched` route fallback and
`OTHER` method normalization in the Rust service, which previously used the
raw path and method. The TypeScript service template and demo now use the
existing `httpMethodLabel` helper for the same canonical method value. The
TypeScript emission fixtures remain `not_implemented`, so these fixes are not
claimed as TypeScript emission conformance evidence.
