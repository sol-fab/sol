# Conformance harness

This is the small W1 implementation around the normative fixtures in
[`../specs/conformance/`](../specs/conformance/README.md). It is a fixture
loader, one-adapter runner and result validator — not a shared test framework.
Each runtime adapter translates the fixture set into that runtime's own tests.
The `sol` adapter does the same for fixtures whose `owner` is `sol`; language
adapters report those fixtures as `not_applicable`.

## Run one adapter

```bash
python3 internal/conformance/run.py \
  --adapter rust \
  --layer core \
  --out conformance-results/rust-core.json
```

The runner validates the fixture set, invokes the adapter command from
[`adapters.json`](adapters.json), checks that the adapter reported every
in-scope fixture exactly once, adds the suite and run provenance, and writes a
[`sol-conformance-result/v1`](../specs/conformance/result.schema.json)
document. Exit code 0 means no `fail` or `error`; 1 means the run contained
one; 2 means the harness or adapter could not produce a valid result.

Verify a result independently of the adapter with:

```bash
python3 internal/conformance/verify.py \
  --result conformance-results/rust-core.json \
  --fixtures internal/specs/conformance/fixtures
```

For the platform-owned contract registration fixture:

```bash
python3 internal/conformance/run.py \
  --adapter sol \
  --layer core \
  --out conformance-results/sol-core.json
```

The Sol adapter also needs the reference runtime probe built:

```bash
dune build internal/conformance/sol/runtime_resolve.exe
```

The verifier recomputes the canonical fixture digest from the supplied fixture
set and checks the result's fixture scope, capability/layer metadata, summary
and declared canonicalization version. The result schema is the shape; the
verifier is the provenance check. It also checks fixture ownership: a
language adapter cannot pass or fail a `sol`-owned fixture, the Sol adapter
cannot pass or fail a `runtime`-owned fixture, and an owner cannot mark its own
fixture `not_applicable`. `not_applicable` records scope, not implementation
elsewhere; the Sol adapter's result is the registration evidence.

Recorded baselines live under [`baselines/`](baselines/). The first one is the
[`2026-12-22-w1`](baselines/2026-12-22-w1/README.md) diagnostic baseline,
captured from the clean W1 revision with the fixture set archived beside the
results. Baselines are historical evidence: do not edit them to reflect later
behavior; capture a new directory instead.

The harness does not interpret a fixture's `data`. It passes these environment
variables to the adapter:

- `SOL_CONFORMANCE_FIXTURES_DIR` — fixture directory;
- `SOL_CONFORMANCE_LAYER` — the layer being run;
- `SOL_CONFORMANCE_OUT` — where the adapter writes its raw JSON result;
- `SOL_CONFORMANCE_REPO_ROOT` — repository root.

## Adapter protocol

An adapter writes one JSON object to `SOL_CONFORMANCE_OUT`:

```json
{
  "runtime": {
    "language": "rust",
    "implementation": "sol-svc, sol-worker, sol-kafka, sol-obs, sol-fn",
    "version": "0.1.0",
    "revision": "git-revision"
  },
  "adapter": {"id": "rust-conformance", "version": "1"},
  "results": [
    {"fixture_id": "svc.built_in_endpoints", "status": "pass", "detail": "..."}
  ]
}
```

Every fixture in the selected layer must appear exactly once. Status is one of
`pass`, `fail`, `not_implemented`, `not_applicable` or `error`. `not_implemented`
and `not_applicable` are explicit, non-silent outcomes; `fail` and `error` make
the run non-zero. The adapter does not supply `capability` or `layer`; the
harness fills them from the fixture set.

## Authoritative result

The authoritative source for a conformance run is the validated result document
written by this runner, with its fixture revision/digest, runtime revision,
adapter version and environment. CI uploads those documents as artifacts; a
capability-status view is derived from them, not maintained as a separate
manual table. The schema is
[`result.schema.json`](../specs/conformance/result.schema.json).

The runner deliberately has no evidence database, no generic scenario engine
and no cross-language execution abstraction. If it starts needing one, stop:
the adapters should translate fixtures into their own native tests.
