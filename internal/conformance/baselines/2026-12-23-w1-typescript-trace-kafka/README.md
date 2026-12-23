# W1 TypeScript trace rerun after Kafka adoption — 2026-12-23

Source revision: `e1251dc948373cf560dad7647e9b39bce9acdbd2` (`e1251dc9`),
clean at generation.

This is a **second targeted follow-up** to the
[`2026-12-22-w1` diagnostic baseline](../2026-12-22-w1/README.md) and the
[`2026-12-23-w1-typescript-trace`](../2026-12-23-w1-typescript-trace/README.md)
TypeScript rerun. The earlier rerun recorded the fix in `@sol-fab/obs@0.5.0`
while `@sol-fab/kafka@0.5.2` still declared `@sol-fab/obs ^0.4.0`; this rerun
records the TypeScript dependency graph after that integration gap was closed.

`@sol-fab/kafka@0.5.3` (PR
[`loganbnielsen/sol-kafka#12`](https://github.com/loganbnielsen/sol-kafka/pull/12),
tag `v0.5.3`) now declares `@sol-fab/obs ^0.5.0`. Its release tests include a
`wrapEachMessage` integration test that rejects an all-zero trace id and an
invalid flags byte, and a resolved-dependency-tree test that requires exactly
one `@sol-fab/obs` copy from the 0.5 line. Sol's TypeScript conformance
package, demo and templates now resolve that same package graph.

## Generation

```bash
python3 internal/conformance/run.py --adapter typescript \
  --layer core --run-id w1-typescript-trace-kafka-2026-12-23 \
  --out internal/conformance/baselines/2026-12-23-w1-typescript-trace-kafka/typescript-core.json
```

The core fixture set used by the run is archived in `fixtures/`. Verify the
result independently with:

```bash
python3 internal/conformance/verify.py \
  --result internal/conformance/baselines/2026-12-23-w1-typescript-trace-kafka/typescript-core.json \
  --fixtures internal/conformance/baselines/2026-12-23-w1-typescript-trace-kafka/fixtures
```

## Recorded status

| Adapter | pass | fail | not_implemented |
|---|---:|---:|---:|
| TypeScript | 13 | 0 | 3 |

The runtime version records `@sol-fab/kafka@0.5.3` and `@sol-fab/obs@0.5.0`.
`trace.traceparent` and `trace.injection_replaces_existing` remain `pass`; the
remaining TypeScript not_implemented fixtures are
`contract.subject_and_registration`, `metrics.vocabulary` and `fn.exit_codes`.

Only the TypeScript core adapter was rerun. The 2026-12-22 diagnostic baseline
and the earlier 2026-12-23 targeted baseline remain historical and are not
edited.
