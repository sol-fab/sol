# W1 TypeScript trace rerun — 2026-12-23

Source revision: `b896571a4fd9e40eeb9bbdfd78ee5aa65c365018` (`b896571a`),
clean at generation.

This is a **targeted follow-up** to the
[`2026-12-22-w1` diagnostic baseline](../2026-12-22-w1/README.md), not a
replacement for it. Only the TypeScript core adapter was rerun, to verify the
`@sol-fab/obs@0.5.0` package fix against the same core fixture set. The older
baseline remains the historical record for Rust, OCaml and the pre-fix
TypeScript behavior.

`@sol-fab/obs@0.5.0` was published from `loganbnielsen/sol-obs` PR #10 / tag
`v0.5.0`. Its parser now rejects malformed fields, reserved-invalid version
`ff`, invalid flags, and all-zero trace/span ids, and it exposes
`injectTraceparent` for case-insensitive replacement of an existing header.
The TypeScript adapter now exercises both behaviors.

## Generation

```bash
python3 internal/conformance/run.py --adapter typescript \
  --layer core --run-id w1-typescript-trace-2026-12-23 \
  --out internal/conformance/baselines/2026-12-23-w1-typescript-trace/typescript-core.json
```

The core fixture set used by the run is archived in `fixtures/`. Verify the
result independently with:

```bash
python3 internal/conformance/verify.py \
  --result internal/conformance/baselines/2026-12-23-w1-typescript-trace/typescript-core.json \
  --fixtures internal/conformance/baselines/2026-12-23-w1-typescript-trace/fixtures
```

## Recorded status

| Adapter | pass | fail | not_implemented |
|---|---:|---:|---:|
| TypeScript | 13 | 0 | 3 |

Compared with the 2026-12-22 baseline, `trace.traceparent` moved from `fail`
to `pass` and `trace.injection_replaces_existing` moved from
`not_implemented` to `pass`. The remaining TypeScript not_implemented
fixtures are `contract.subject_and_registration`, `metrics.vocabulary` and
`fn.exit_codes`.

The adapter imports `@sol-fab/obs@0.5.0` directly. `@sol-fab/kafka@0.5.2` still
declares `^0.4.0`, so npm resolves a nested 0.4.0 copy for that package; lifting
that floor requires a later `@sol-fab/kafka` release and is not claimed here.
