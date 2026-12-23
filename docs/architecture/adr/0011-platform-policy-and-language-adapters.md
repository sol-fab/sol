# ADR 0011: platform policy, language adapters, and capability status

- **Status:** Accepted
- **Date:** 2026-12-22
- **Source:** operator decision following the language-boundary architecture
  review
- **Related:** [ADR 0009](0009-one-product-contract.md),
  [ADR 0010](0010-rust-application-language.md), DEC-022 (language parity),
  DEC-025 (framework distribution), DEC-026 (production profile), DEC-028
  (worker readiness), DEC-063 (Sol-to-Sol identity), DEC-064 (observability
  identity), `internal/specs/framework-conventions.md`,
  `internal/specs/conformance/README.md`,
  `internal/specs/language-conformance-plan.md`

## Context

Adding Rust exposed which parts of Sol are genuinely language-specific and
which are platform policy that happened to be implemented once per language.
The clearest case is contract reconciliation: every application language had
to provide its own `contract/run` program, so the deployment lifecycle
depended on executing application code in each language's toolchain. The same
risk appears in jobs/outbox state transitions, workload-identity verification,
telemetry exporters, and any future language.

That duplication is a maintenance and correctness problem. The TypeScript
DLQ naming divergence is the concrete example: two implementations of the same
convention disagreed, and a write-up of per-language capabilities could not
establish behavioral equivalence. A capability matrix records implementation
progress; it does not by itself define what users can rely on.

ADR 0009 established one product contract across providers and languages,
tracked by evidence rather than support tiers, and called TypeScript a
first-class language while its evidence was incomplete. That leaves two
questions unresolved: who owns a piece of policy, and how a language's
support is communicated without turning evidence gaps into marketing claims.

## Decision

### 1. Ownership boundary

Each concern has one authoritative owner. A language may have an adapter for a
concern, but it must not have an independent implementation of the same
policy.

| Concern | Authoritative owner | What language packages do |
|---|---|---|
| Contract discovery, projection, reconciliation, compatibility and registration | Sol | Supply generated types, codecs and compile-time ergonomics; deploy does not execute application code for registration |
| Schema and transactional state transitions for jobs/outbox | Postgres schema and Sol-owned canonical SQL contract | Thin transaction/query adapters; scheduling, polling, backoff, worker lifecycle and application ergonomics remain runtime/SDK work |
| Telemetry routing, collection and storage | Platform collector and observability platform | Emit the contract's identity, names, labels and trace context; collector/runtime adapters do not define the vocabulary |
| Workload identity policy | Sol security contract | Verify and enforce the policy with a maintained library; shared vectors prove the implementation |
| Deployment lifecycle, release records and qualification evidence | Sol | Provide the runtime entrypoints the lifecycle launches |
| HTTP service lifecycle | Language runtime | Implement it conforming to the normative contract |
| Kafka consumer lifecycle | Language runtime | Implement it conforming to the normative contract |
| Application-facing types and ergonomics | Language SDK | Provide idiomatic APIs with the contract's semantics |
| Build and toolchain integration | Language runtime/SDK | Invoke Cargo, Dune, npm etc. within Sol's workspace conventions |

The ownership boundary is about policy, not about eliminating per-language
code. An HTTP adapter, a consumer loop, an error type or an idiomatic handler
API belongs in the language. A rule that the same workspace in every language
must obey belongs to Sol, the database or the platform.

Where the boundary requires an executable — for example an in-cluster contract
reconciler — Sol may use its existing deployment machinery or a Sol-owned
release image. The decision is about ownership, not about adding another
named binary.

### 2. The language-multiplication invariant

Adding a language should increase the number of implementations of
language-specific behavior, not the number of implementations of platform
policy.

Every architecture proposal should answer:

1. Is this platform policy or runtime behavior?
2. Where is the authoritative implementation?
3. Does adding another language require duplicating policy?
4. How is behavioral conformance demonstrated?
5. Which shared fixture or vector proves the behavior?

If the same rule requires a new implementation in each language, the rule is
in the wrong place unless the language-specific part is genuinely the
mechanism (an HTTP server, a Kafka client, a type system) and not the policy
(drain semantics, Ack/Fail semantics, DLQ naming).

### 3. Normative contract, diagnostic baseline, conformance result

Three records are distinct and must not be conflated:

- **Normative contract** — the versioned statement of what Sol promises,
  expressed in the reference documents, ADRs, framework conventions and the
  fixtures under `internal/specs/conformance/`. Changing it is a deliberate
  contract decision.
- **Diagnostic baseline** — what a particular implementation currently does at
  a named revision. It is evidence, not a promise. It may contain known
  divergences, including bugs, and must never be used to weaken the normative
  contract.
- **Conformance result** — the result of running a runtime's adapter against
  the normative fixtures for a named capability, environment and revision. A
  failure is reported as a failure, not converted into an expectation.

Sharing the behavioral specification and fixtures does not require sharing
test implementation. Each runtime provides the smallest adapter that executes
the fixtures and reports externally observable behavior; implementation
details remain unconstrained. The core suite runs in CI without cloud
infrastructure; real-broker, cluster and cloud runs are additional
qualification layers.

The suite may land before every runtime passes it. Capture current behavior
separately as the diagnostic baseline, and establish the normative fixtures
from the contract. Existing bugs are not a reason to include them in the
contract.

Platform-owned fixtures declare `owner: sol`. Language adapters report those
fixtures as `not_applicable`, and a Sol adapter result is the evidence for
their behavior. `not_applicable` is a statement about an adapter's scope, not
evidence that another owner implemented the behavior; the harness and verifier
enforce this ownership boundary.

### 4. Capability status vocabulary

**"First-class language" means membership in the application contract**: the
language is scaffolded, buildable, has runtime SDKs and appears in the
language-neutral application model. It is not a claim that every capability
is production-qualified.

Capability status is a separate, evidence-derived statement, scoped to a named
capability and environment:

- **Experimental** — usable, not conformance-gated, and the interface may
  change. A capability with no conformance result is Experimental.
- **Supported** — the documented capability set passes the normative
  conformance suite for the named environments. There is no production-profile
  promise.
- **Production-qualified** — Supported, plus the production-profile
  requirements and live evidence for the named provider and environment.

Status is derived from evidence, not declared as marketing. It is scoped to
(capability, environment, evidence revision), is revocable when the evidence
or conformance result changes, and does not require feature parity for the
top level: it requires satisfying Sol's documented guarantees for the named
capability. Platform-owned capabilities (contract reconciliation, telemetry
routing, deployment lifecycle) have one Sol-wide status; they are not
language capabilities.

At adoption of this record the shared conformance suite is being introduced,
so runtime capabilities without a conformance result remain Experimental.
The product evidence table remains the measurement of qualification evidence;
it does not by itself assign a status.

### 5. Sequencing and scope

The first deliverables are documentation: this ADR, the conformance
specification with initial fixtures, and an implementation plan with
independently reviewable increments. The plan must allow Rust runtime work to
proceed in parallel; platform improvements are not prerequisites for shipping
Rust's language-specific runtime pieces.

The increments are:

1. establish the normative behavioral contract and initial fixtures;
2. move contract reconciliation to Sol ownership and remove the requirement
   that each application runtime provide a contract registration executable;
3. establish database-owned jobs/outbox state transitions and shared
   integration tests;
4. decide telemetry routing and the workload-identity validation contract
   with measured spikes and shared vectors;
5. bring each language, including Rust, to conformance capability by
   capability, updating status only from results.

Each increment is independently reviewable and does not require an umbrella
"platform rewrite" PR. This work is limited to seams where policy duplication
already exists or the new language would create it. The collector and auth
library decisions are spikes, not prerequisites for every other change.

### 6. Relationship to existing decisions

ADR 0009's evidence table remains the measurement of deployment and
qualification evidence, not a permanent support tier. This record defines how
that evidence is communicated as capability status and who owns the policy
being measured.

ADR 0010's "first-class Rust language" means membership in the contract under
this record. Rust's capability status follows from conformance and
qualification results, not from the language being in the contract.

The production-profile preflight and qualification gates are unchanged. A
refusal at a gate is an evidence gate, not a language tier.

## Consequences

- Adding a language is reviewed against the ownership table; a new
  per-language implementation of shared policy is a design defect.
- "Supported" requires a passing conformance result for a scoped capability,
  and "Production-qualified" requires production-profile evidence. Status is
  recorded with its scope and evidence revision.
- Sol-owned contract reconciliation has landed; the per-language `contract/run`
  programs and application-image contract binaries are removed, and pre-alpha
  has no compatibility path to preserve.
- The conformance specification and fixtures are the normative behavioral
  authority; diagnostics are kept separate and may show failures.
- The README and compatibility docs use the vocabulary; the evidence table
  remains the underlying measurement.
- Future language work is expected to add adapters, not copies of Sol's
  policy. A proposal that cannot point to its authoritative policy owner or
  its conformance vector is incomplete.

## Non-goals

Language-agnostic developer APIs; rewriting existing framework
implementations; moving all job scheduling or application ergonomics into SQL;
making collector or auth-library changes prerequisites for unrelated work; a
broad architectural cleanup of every existing abstraction; and production
qualification of every capability.
