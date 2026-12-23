# W1 core baseline with Sol-owned registration — 2026-12-23

Source revision: `4b2adf750907e5cce2f58df318fa791d183529ee` (`4b2adf75`),
clean at generation.

This is the first core baseline after W1 gained explicit fixture ownership. It
is a full four-adapter run: OCaml, Rust, TypeScript and the Sol platform
adapter. It supersedes the earlier 2026-12-22 diagnostic baseline as the
current full core snapshot, while the older baseline and the targeted
TypeScript trace reruns remain historical evidence.

`contract.subject_and_registration` declares `owner: sol`. The language
adapters therefore report it as `not_applicable`; that is a scope statement,
not evidence that registration passed. The Sol adapter (`runtime.language:
"sol"`) is the owner of that fixture and records `pass` in
[`sol-core.json`](sol-core.json). The harness and verifier reject a
non-owner adapter claiming a pass/fail result for a Sol-owned fixture, and
reject the Sol adapter claiming a runtime-owned fixture or marking its own
fixture `not_applicable`.

The Sol result exercises the production `sol contract project` / `apply`
commands against a stub registry: one v1 projection, subject naming from
`<topic>-value`, FULL compatibility before registration, fatal compatibility
and registration failures, and the read-only `Kafka_service.Schema.resolve`
runtime path (registered id read, unregistered subject rejected, no registry
writes). No new status value or cross-runtime aggregation layer was added.

## Generation

The full core set was run from the clean revision:

```bash
python3 internal/conformance/run.py --adapter ocaml --layer core \
  --run-id w1-platform-registration-2026-12-23 --out conformance-results/ocaml-core.json
python3 internal/conformance/run.py --adapter rust --layer core \
  --run-id w1-platform-registration-2026-12-23 --out conformance-results/rust-core.json
python3 internal/conformance/run.py --adapter typescript --layer core \
  --run-id w1-platform-registration-2026-12-23 --out conformance-results/typescript-core.json
python3 internal/conformance/run.py --adapter sol --layer core \
  --run-id w1-platform-registration-2026-12-23 --out conformance-results/sol-core.json
```

The core fixture set at that revision, including the owner declaration, is
archived in `fixtures/`. Verify each result against it:

```bash
python3 internal/conformance/verify.py \
  --result internal/conformance/baselines/2026-12-23-w1-platform-registration/<adapter>-core.json \
  --fixtures internal/conformance/baselines/2026-12-23-w1-platform-registration/fixtures
```

## Recorded status

| Adapter | pass | fail | not_implemented | not_applicable |
|---|---:|---:|---:|---:|
| OCaml | 14 | 0 | 1 | 1 |
| Rust | 13 | 0 | 2 | 1 |
| TypeScript | 13 | 0 | 2 | 1 |
| Sol | 1 | 0 | 0 | 15 |

Remaining language gaps:

- OCaml: `metrics.vocabulary`.
- Rust: `contract.projection.v1`, `metrics.vocabulary`.
- TypeScript: `metrics.vocabulary`, `fn.exit_codes`.

The Sol adapter owns `contract.subject_and_registration` and reports it
`pass`; its other 15 core entries are `not_applicable` because those fixtures
are owned by language runtimes. The former language `not_implemented` entries
for registration are gone.
