# ADR 0010: Rust as a first-class application language

- **Status:** Accepted
- **Date:** 2026-12-22
- **Source:** operator decision
- **Related:** [ADR 0009](0009-one-product-contract.md),
  [ADR 0011](0011-platform-policy-and-language-adapters.md), DEC-022 (language
  parity), DEC-025 (framework distribution), DEC-026 (production profile),
  DEC-028 (worker readiness), DEC-063 (Sol-to-Sol identity), DEC-064
  (observability identity), `docs/DEVELOPER_EXPERIENCE.md`,
  `docs/deployment/compatibility.md`,
  `internal/specs/framework-conventions.md`,
  `internal/specs/rust-capability-inventory.md`,
  `internal/specs/conformance/README.md`,
  `internal/specs/language-conformance-plan.md`

## Context

Sol's application model is language-neutral: a workspace, domains, units,
typed events, the runtime contract and the deployment compiler are defined
once, and OCaml and TypeScript are first-class implementations of that
contract. TypeScript is the broad on-ramp; OCaml remains the deeper-supported
path where the architecture is proven.

Rust now has a mature backend ecosystem (`tokio`, `axum`/`hyper`/`tower`,
`rdkafka` over the same `librdkafka` the OCaml client wraps, `sqlx`, `serde`,
`jsonwebtoken`, `prometheus`, `reqwest`), and its type system has the same
properties Sol already leans on in OCaml: no null, errors as values, exhaustive
enums, ownership, and explicit cancellation. Those crates remove much of the
plumbing Sol had to build for OCaml; they do not remove any of the contract
Sol's framework implementations own.

The operator decided Rust should be the third first-class application
language. This record fixes what that means and keeps the qualification
boundary honest.

## Decision

### 1. Position in the language set

Rust is a first-class Sol application language alongside OCaml and TypeScript.
OCaml remains the deepest-supported and best-evidenced path; Rust is the
high-assurance, ecosystem-leveraged path; TypeScript remains the broad
on-ramp. TypeScript support is retained, not replaced.

Under [ADR 0011](0011-platform-policy-and-language-adapters.md), "first-class"
here means membership in the application contract. Rust capability status is
separate: it is derived from conformance and qualification evidence, and the
initial Rust runtime capabilities are Experimental until the shared
conformance suite reports on them.

### 2. What first-class means

Rust implements the same language-neutral application contract as the other
languages: `-svc`, `-worker` and `-fn`; the runtime endpoints, lifecycle and
exit codes; the `SOL_*` identity; metric names and labels; trace propagation;
the Confluent wire format; read-only schema resolution at runtime and
registered schemas before rollout; Ack/Fail consumer semantics; the canonical
DLQ name; the retry policy vocabulary; and the declared resource-naming
contract. Parity is capability and behavioural parity, not implementation
parity (DEC-022).

A workspace declares `language: rust` in `sol.yml`; language is still never
inferred from a Cargo file or directory name. `sol new` records the language
it wrote. The Rust framework lives in first-party crates, the same way the
other languages have first-party packages; application code does not have to
discover an undocumented combination of ecosystem crates to satisfy Sol's
policy.

The local path — scaffolding, building, `sol local run` and local deployment —
is the first qualification target. AWS, GCP and the `production-single-region`
profile admit Rust only when evidence exists; until then
`supported_by_profile` still refuses it, as it does for TypeScript. A refusal
is an evidence gate, not a permanent product tier.

### 3. Stack

Sol's Rust implementation uses one curated stack: Tokio for the runtime, Axum
for the HTTP adapter, `rdkafka` over the pinned librdkafka binding for Kafka,
`serde` for values and schemas, a maintained JWT/OIDC library for workload
identity, `prometheus` for metric exposition, and `reqwest` for the HTTP policy
calls. The initial workload-identity adapter uses `jsonwebtoken` with OIDC
discovery/JWKS provisionally; the validation contract, shared security vectors
and library choice are W4 in the plan. Postgres access arrives with
`sol-jobs`/`sol-outbox`; the database-owned contract in ADR 0011, not a second
language-specific model, decides the state transitions.

The adapter re-exports the Axum version it was built against so an application
does not independently choose a router, extractor or middleware API that
drifts from the lifecycle and auth layer. Where policy lives (lifecycle,
identity, Kafka outcomes, retries), the application programs against Sol's
types, not raw transport APIs.

### 4. Distribution and build

The first-party crates live under `framework/rust/` in this repository and
form a Cargo workspace rooted at the repository's `Cargo.toml`. Generated
workspaces pin those crates by immutable git revision, the Rust analogue of
the OCaml workspace's opam revision pin; sources are never copied into an
application. Extraction to independent repositories follows DEC-025 when the
crates are published, not before.

`sol new svc|worker|fn --language rust` scaffolds a unit with a `Cargo.toml`,
`Dockerfile`, `sol.toml` and entry point. `sol local run` builds with Cargo and
runs the target binary; the generated image is built from the same Cargo
project.

### 5. Evidence and enforcement

`internal/specs/framework-conventions.md` remains the index of every
cross-language convention. The Rust verdicts live in
`internal/specs/rust-capability-inventory.md`. A convention row with no Rust
verdict is a documentation failure, and a gap that is not recorded is an
unqualified claim. The inventory is the source for the README's evidence
table and for the next parity tickets.

### 6. First increment

This decision establishes:

- `sol-obs` (identity, trace propagation, metric vocabulary and exposition,
  Loki push), `sol-retry`, `sol-kafka` (contracts, Confluent wire format,
  schema registry policy, topic provisioning, DLQ naming, producer/consumer
  configuration), `sol-svc` (lifecycle, health/readiness/metrics, workload
  identity, peer calls), `sol-worker` (Ack/Fail consumer loop, DLQ routing,
  metrics) and `sol-fn` (run-once execution, exit codes, signals, Pushgateway);
- the `svc-rs`, `worker-rs` and `fn-rs` scaffolds;
- CLI language support, `sol local run` for Cargo units, the `-fn` schedule
  path, and Rust event-binding / peer-binding generation;
- the ADR, the Rust capability inventory and the evidence-table rows.

The first increment deliberately does **not** add:

- Sol-owned contract reconciliation (W2 of the implementation plan): until it
  lands, deployment still expects a workspace-supplied `contract/run` entry
  point, so a Rust-only workspace has no delivered registration step. The fix
  is that platform workstream, not a Rust-specific runner;
- `sol-jobs` or `sol-outbox` crates;
- OTLP/Tempo span export (trace propagation is implemented, export is not);
- user-JWT or API-key route authentication (workload identity is);
- ES512 token verification (the chosen JWT crate does not expose it);
- production-profile qualification on any cloud.

Each gap is a recorded verdict in the inventory, not a different contract.
The sequencing for closing them, and the conformance vocabulary that determines
when Rust's runtime capabilities become Supported or Production-qualified, are
in `internal/specs/language-conformance-plan.md` and
`internal/specs/conformance/README.md`. Platform improvements are not
prerequisites for Rust's language-specific runtime work.

## Consequences

- The application contract, compatibility table and README support table gain
  a Rust column or rows; OCaml and TypeScript rows are unchanged.
- A Rust unit is a normal Sol unit: discovery, rendering, namespaces, secrets,
  readiness, release identity and rollback are language-neutral. Only the
  build, entry point and framework implementation differ.
- Adding Rust does not change the production-profile preflight: it continues
  to admit only OCaml until the evidence gate is satisfied.
- The shared conformance suite, when it lands, covers Rust on the same terms
  as the other languages; a language-specific implementation is not evidence
  that the contract holds.

## Non-goals

Rewriting the Sol CLI or platform in Rust; removing or deprecating OCaml or
TypeScript; making Rust a production-qualified language before its evidence
exists; and turning `sol local deploy` or a hosted environment into a
special-case path for Rust.
