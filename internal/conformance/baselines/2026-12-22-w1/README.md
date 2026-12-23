# W1 diagnostic baseline — 2026-12-22

Source revision: `c376949dc9b369faf5e898dd842dcceaf550aaa4`
(`c376949d`).

This is a **diagnostic baseline**, not the normative contract and not a
capability-status claim. It records what the OCaml, Rust and TypeScript
adapters observed against the core fixture set at the source revision. It is
expected to contain failures; those are evidence and must not be edited away.
Capture later behavior in a new baseline directory, not by editing this one.

The result documents remain `sol-conformance-result/v1` documents. Their
`run.id` is `w1-diagnostic-baseline-2026-12-22`; this directory and that id
identify their diagnostic purpose.

## Generation

The files were generated on a clean checkout of the source revision with:

```bash
python3 internal/conformance/run.py --adapter rust \
  --layer core --run-id w1-diagnostic-baseline-2026-12-22 \
  --out conformance-results/rust-core.json
python3 internal/conformance/run.py --adapter ocaml \
  --layer core --run-id w1-diagnostic-baseline-2026-12-22 \
  --out conformance-results/ocaml-core.json
python3 internal/conformance/run.py --adapter typescript \
  --layer core --run-id w1-diagnostic-baseline-2026-12-22 \
  --out conformance-results/typescript-core.json
```

The core fixture set at that revision is archived in `fixtures/`. This keeps
the baseline verifiable after the live fixture tree changes. To verify each
result against the exact archived fixture set:

```bash
python3 internal/conformance/verify.py \
  --result internal/conformance/baselines/2026-12-22-w1/rust-core.json \
  --fixtures internal/conformance/baselines/2026-12-22-w1/fixtures
```

The same command applies to `ocaml-core.json` and `typescript-core.json`.

## Recorded status

| Adapter | pass | fail | not_implemented |
|---|---:|---:|---:|
| Rust | 13 | 0 | 3 |
| OCaml | 14 | 0 | 2 |
| TypeScript | 11 | 1 | 4 |

Explicit gaps at this revision:

- Rust: `contract.projection.v1`, `contract.subject_and_registration`,
  `metrics.vocabulary`.
- OCaml: `contract.subject_and_registration`, `metrics.vocabulary`.
- TypeScript: `contract.subject_and_registration`, `metrics.vocabulary`,
  `trace.injection_replaces_existing`, `fn.exit_codes`.

TypeScript also records a conformance failure at `trace.traceparent`: the
published package accepts an all-zero trace id where the normative fixture
requires rejection. This is a finding for the `@sol-fab/obs` package, not a
reason to weaken the fixture.
