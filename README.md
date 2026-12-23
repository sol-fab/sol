<p align="center">
  <img src="./docs/assets/sol-logo.png" alt="Sol" width="300">
</p>

# Sol

Sol is an open-source software factory for backend systems. Write domain logic in **OCaml, TypeScript or Rust** — all three are first-class application languages on one language-neutral platform. Sol scaffolds, builds, packages, and deploys any of them, against a single contract: the same schema-registry conventions, trace propagation, metric vocabulary, retry/DLQ semantics, and deploy lifecycle, in every language. OCaml is the deepest-supported path and where Sol's architecture is proven; Rust is the high-assurance path that leans on its mature backend crates; TypeScript is the broadest on-ramp for backend developers. (Sol's own CLI and platform are written in OCaml, and are language-neutral in what they do.) Its conventions are regular enough that AI coding agents produce correct output without touching Kubernetes internals, and OCaml's type system (no null, errors as values, exhaustive pattern matching, Eio's structured concurrency) catches entire classes of bugs before they ship.

Sol's promise is a PaaS-simple deployment experience on infrastructure you own.
The factory is Sol's; the cloud account, registry, database and DNS are yours, and
stopping use of Sol does not stop what it deployed. Workloads can run on a
Kubernetes target Sol manages, or on provider-managed serverless compute
(AWS Lambda and GCP Cloud Run) with the same application model. There is no Sol-operated
control plane in the core product: everything on the happy path runs from the Sol
CLI, your own CI, or resources Sol installs into your account. Setup is designed
to happen once per account; after that, deployment is essentially
`sol deploy <target>`. The intended experience — and what is implemented versus
still planned — is in
**[The Sol developer experience](docs/developer-experience.md)**.

---

## What it looks like

```ocaml
(* app/payments/charge_svc/lib/handler.ml — routes, trimmed *)
let routes pool = [
  Route.external_ (Route.get "/health" (fun _req -> Response.ok "ok"));
  Route.external_ (Route.post "/charges" (fun req -> (* validate req.body, then: *)
    match Notification.insert pool ~charge_id ~customer_id ~amount_cents ~currency with
    | Ok ()   -> Response.json ~status:202 (Printf.sprintf {|{"id":"%s","accepted":true}|} charge_id)
    | Error e -> Response.internal_error ("db insert failed: " ^ Pg_error.to_string e)));
]
```

```ocaml
(* bin/main.ml — the entrypoint, trimmed: env/observability/db-pool setup omitted *)
let () = Eio_main.run @@ fun env ->
  (* ... build `obs` (observability handle) and `pool` (DB pool) here ... *)
  Service.run (Handler.routes pool) ~env ~ot:obs ()
  |> Result.map_error Service.run_error_to_string
  |> function Ok () -> () | Error e -> failwith e
```

Sol owns the server lifecycle, graceful shutdown, structured logging, metrics, tracing, packaging, and deployment. You write routes, handlers, and domain logic.

---

## Quickstart

**Prerequisites:** k3d, Helm, Docker, kubectl, and `librdkafka-dev`/`libpq-dev`/`libpq5`.

```bash
# Install (Linux x86_64) — replace vX.Y.Z with the latest release:
# https://github.com/sol-fab/sol/releases
curl -L https://github.com/sol-fab/sol/releases/download/vX.Y.Z/sol-vX.Y.Z-linux-x86_64.tar.gz | tar xz
export PATH="$PWD/sol-vX.Y.Z/bin:$PATH"
sol assets                # check the install: where its assets come from, and that each is there

sol new workspace pluto
cd pluto

# Ignored local inputs, one file per unit:
for unit in payments/charge_svc comms/notify_worker; do
  mkdir -p "sol/secrets.local/${unit%/*}"
  cat >"sol/secrets.local/${unit}.env" <<'SECRETS'
POSTGRES_URL=postgresql://postgres:dev@postgresql.postgresql.svc.cluster.local:5432/dev
SOL_API_KEY=dev-internal-key
SECRETS
done

# Infrastructure is ready after the first deploy refuses pending migrations.
sol local deploy
sol local migrate
sol local deploy         # build + deploy, reusing the cluster

curl localhost:8080/health
# ok
```

That's a real HTTP service, backed by a Kafka worker and PostgreSQL, with logs and metrics already flowing. Continue with the **[Tutorial](docs/guides/tutorial.md)** for the full walkthrough — publishing events, database migrations, Grafana dashboards, production deploys, and rollbacks.

This is the **local** path, and it needs no cloud account. Deploying the same
workspace to your own AWS or GCP runs `sol deploy <env>/<provider>/<region>`: the
first run observes the account's durable installation, sets it up in place if it is
missing, reconciles the environment, establishes its own cluster access as the
target's deploy identity, and continues into the application. A target can also
select `execution: serverless` to deploy `-svc` and `-fn` units to AWS Lambda or
GCP Cloud Run/Cloud Run Jobs without a Kubernetes cluster; the
**[installation and first-deploy guide](docs/guides/installation.md)** is the
Kubernetes path end to end, and
**[serverless execution](docs/deployment/serverless-experimental.md)** covers the
managed-compute path and its current limits.
The intended first-run flow, its current status, and what stays your
responsibility are in **[The Sol developer experience](docs/developer-experience.md)**.

A release is self-contained: `sol-vX.Y.Z/bin/sol` uses only the assets in
`sol-vX.Y.Z/share/sol/vX.Y.Z/` (Terraform roots, Helm values, dashboards) and the
migration-runner image published with that version, pinned by digest
(see [installation](docs/guides/installation.md)). It needs glibc 2.35 or newer
(Ubuntu 22.04+) and the `librdkafka1`, `libpq5` and `libgmp10` libraries. The install can be
read-only: `sol plan` and `sol deploy` run Terraform in a working directory of its own per target,
under `~/.local/share/sol/terraform/`.

The CLI and its platform assets need no Sol checkout, and neither does a
generated OCaml workspace: it pins the framework packages to the exact revision
the release was built from, and `opam install . --deps-only` fetches that commit.
To test uncommitted framework changes, install the framework from a checkout with
`bash platform/local/scripts/prepare-framework-deps.sh`; that changes your switch,
not the workspace pin.

### Building from source (contributors)

The tarball above is the supported install. Building `sol` from a checkout needs
a little more, and none of it is covered by `dune build` alone:

- **OCaml 5.4.1 or newer.** `dune-project` requires `ocaml >= 5.4.0`. Refresh the
  opam index first (`opam update`) — a stale index does not know about 5.4.1 — then
  `opam switch create 5.4.1` and `opam install dune` (a fresh switch has no dune).
- **System packages:** `librdkafka-dev libpq-dev libpq5 build-essential pkg-config`.
- **Rust framework work:** Rust >= 1.88 (the application crates are in
  `framework/rust/`; `cargo test --workspace`).
- **Eleven external `*-eio` packages.** `sol.opam` depends on `kafka-eio`,
  `obs-eio`, `obs-loki-eio`, `obs-prometheus-eio`, `obs-tempo-eio`, `pg-eio`,
  `aws-eio`, `s3-eio`, `dynamodb-eio`, `lambda-eio`, and `https-eio`. Several are
  not on opam yet. `support-refs.txt` declares the exact commit of each that this
  revision builds against; pin them all with
  `bash internal/ci/pin-support-packages.sh`, then
  `opam install --deps-only --with-test .`.
- **Build:** `dune build cli/bin/main.exe`; the binary lands at
  `_build/default/cli/bin/main.exe`.
- **Verification map:** [`internal/ci/README.md`](internal/ci/README.md) records
  the required check, suite memberships, change-category coverage and CI costs.
- **Execution boundaries:** [`docs/architecture/execution-boundaries.md`](docs/architecture/execution-boundaries.md)
  maps workload kinds, local/managed runtimes and provider adapters.

**[`internal/pipeline/dogfood/DOGFOOD.md`](internal/pipeline/dogfood/DOGFOOD.md)** has the full
local-substrate walkthrough, including the exact dependency commands.

---

## What Sol handles

- **Kafka** — topic provisioning, schema registration, Confluent wire format, producer/consumer lifecycle
- **HTTP** — REST routing, middleware, request/response types
- **Storage** — PostgreSQL via caqti, typed table functor, migrations
- **Observability** — structured logs to Loki, metrics to Prometheus, Grafana dashboards, wired automatically
- **Deployment** — Kubernetes manifests, Terraform for cloud infrastructure, Argo CD for GitOps, CI workflow references, and target-scoped serverless compute (AWS Lambda, GCP Cloud Run/Cloud Run Jobs)

You write domain logic. Sol handles the factory work: scaffold, build, package, deploy, observe, inspect, roll back.

---

## Application model

A Sol workspace organizes services by domain team, with typed events as the only contract between them. `sol new workspace` scaffolds an `-svc` and a `-worker`; `sol new fn`/`sol new worker`/`sol new svc` add more as a workspace grows:

```
myapp/
  events/payments/charged.ml     ← event contract, owned by the publishing team
  app/
    payments/charge_svc/         ← REST API service   (-svc)
    comms/notify_worker/         ← Kafka consumer      (-worker)
    billing/invoice_fn/          ← scheduled or HTTP function (-fn)
  db/migrations/
  dune-project
```

`-svc` is a REST API service, `-worker` is a Kafka consumer, and `-fn` is a scheduled function or a single HTTP-triggered handler — the three primitives every domain team builds with. Teams don't share code across domains; they publish and subscribe to typed Kafka events, enforced at the wire level by Sol's schema registry integration.

See [Product Architecture](docs/architecture/product-architecture.md) for the full factory model and design principles.

### Serverless execution

A target with `execution: serverless` deploys the same `-svc` and `-fn`
declarations without a Kubernetes cluster:

- AWS Lambda for `-svc`, run-once `-fn`, and public HTTP `-fn` composed on one
  API Gateway HTTP API;
- GCP Cloud Run for `-svc` and HTTP `-fn` (public or internal), Cloud Run Jobs
  for run-once `-fn`, and one API Gateway for public HTTP functions.

Serverless execution is experimental and tracked separately from the primary
Kubernetes path. The current `-worker` Kafka semantics are Kubernetes-only;
there is no managed substitution. Task handlers remain a standalone
`sol task aws`/`sol task gcp` lifecycle rather than a target-scoped serverless
component. See
[serverless execution](docs/deployment/serverless-experimental.md) for the
support matrix, identity model, evidence, and explicit limits.

### TypeScript

TypeScript is a first-class application language: the same application model
and operational conventions, implemented idiomatically on the Node ecosystem
(`kafkajs`, `pg`, Fastify, `prom-client`) with Sol supplying only the
semantics and integration glue those libraries do not. Today that layer is four
published npm packages, all Apache-2.0:

- [`@sol-fab/kafka`](https://github.com/loganbnielsen/sol-kafka) — Kafka policy
  layer over `kafkajs`: schema-registry ordering/fatality, explicit topic
  provisioning, the Confluent wire format, decode/retry/crash routing, retry/DLQ
  record conventions, and trace propagation.
- [`@sol-fab/obs`](https://github.com/loganbnielsen/sol-obs) — metric names,
  label vocabularies, Loki push shape, and W3C `traceparent` propagation, so TS
  and OCaml workloads land in the same Grafana panels and Tempo traces.
- [`@sol-fab/svc`](https://github.com/sol-fab/sol-typescript) — the service
  lifecycle contract: readiness, shutdown delay, bounded drain
  (`drainTimeoutMs`, matching the OCaml `sol-svc`'s `drain_timeout_s`),
  idempotent `SIGTERM`/`SIGINT` handling, workload-identity verification and
  declared-peer helpers.
- [`@sol-fab/worker`](https://github.com/sol-fab/sol-typescript) — the worker
  lifecycle contract plus `createWorkerHealth`: group-join readiness,
  heartbeat liveness and the `/readyz`/`/livez` responses the manifest probes.
- [`@sol-fab/fn`](https://github.com/sol-fab/sol-typescript) — the run-once
  `-fn` contract: exit 0/1/130, SIGTERM cancellation, invocation metrics and the
  Pushgateway push.

`@sol-fab/worker` 0.2.0 and `@sol-fab/fn` 0.1.0 are source-complete; publication
and live generated-workspace evidence are the remaining admission gate for the
TypeScript production preflight — see
[compatibility](docs/deployment/compatibility.md).

Ownership follows the extraction: `@sol-fab/kafka` and `@sol-fab/obs` each live
in their own public repository with their own CI, while `@sol-fab/svc` and
`@sol-fab/worker` share
[`sol-fab/sol-typescript`](https://github.com/sol-fab/sol-typescript).
All four are published with build provenance, the same extraction pattern used
for the OCaml `*-eio` packages. They are consumed from npm; this repo no longer
carries `packages/`. Releases are tokenless (npm trusted publishing / OIDC).

The runnable showcase is
[`examples/pluto/app/demo_ts`](examples/pluto/app/demo_ts/README.md): a
TypeScript `-svc` and `-worker` deployed by the same Sol CLI and Kubernetes
machinery, exercising a live cross-service, trace-linked Kafka run. It installs
`@sol-fab/*` from npm and is deliberately its own npm project root — it also
serves as the conformance fixture proving a Sol workspace needs no enclosing
JavaScript workspace to consume them (DEC-024). CI deploys it for real
(`golden-path-smoke-ts`, plus the demo's own install/typecheck and Dockerfile
smoke jobs), so the deployed path is exercised, not merely claimed.

`sol new svc`, `sol new worker` and `sol new fn` support `--language typescript`
and `--language rust`; OCaml remains the default. See
[application authoring](docs/guides/application-authoring.md) for the languages.

### Rust

Rust is a first-class language in the contract-membership sense ([ADR 0012](docs/architecture/adr/0012-rust-application-language.md),
[ADR 0013](docs/architecture/adr/0013-platform-policy-and-language-adapters.md)):
the same application model and operational conventions, implemented on the
Rust ecosystem (`tokio`, `axum`, `rdkafka` over the same `librdkafka` the OCaml
framework uses, `serde`, `jsonwebtoken`, `prometheus`) with first-party crates
supplying Sol's policy. The crates live in
[`framework/rust/`](framework/rust/README.md): `sol-obs`, `sol-retry`,
`sol-kafka`, `sol-svc`, `sol-worker` and `sol-fn`. A generated workspace pins
them by immutable git revision, like the OCaml workspace pins its opam
packages.

Rust is pre-qualification: scaffolded `-svc`, `-worker` and `-fn` units build
and the local path is exercised, but cloud deployment, production-profile
admission and the full contract are still gaps recorded in the
[Rust capability inventory](internal/specs/rust-capability-inventory.md). The
contract-registration path is Sol-owned deployment reconciliation, not a
Rust-specific runner; Rust also lacks `sol-jobs`/`sol-outbox`. Under ADR 0013,
Rust runtime capabilities are **Experimental** until they pass the shared
conformance suite; being a first-class language does not mean every capability
is supported or production-qualified.

---

## Deployment

Sol deploys Kubernetes workloads by default and can also run them on
provider-managed serverless compute. Run locally against a k3d cluster with
`sol local deploy`, ship to your own Kubernetes infrastructure with
`sol deploy <env>/<provider>/<region>` (direct or GitOps), or select
`execution: serverless` for AWS Lambda or GCP Cloud Run/Cloud Run Jobs. The same
application model compiles to Kubernetes manifests and Terraform for Kubernetes
targets; serverless targets translate the same unit declarations to the
provider's native service, job, identity, and IAM model. The whole-target deploy
reconciles the underlying cluster, registry, and database in your own cloud
account; Sol never owns your infrastructure.

Two things are worth distinguishing, because conflating them is the usual source
of lifecycle confusion:

- **Installation** is the durable, account-level layer — Terraform state and
  locking, the provisioner/deploy/operator identities, and the delegated DNS
  zone. It is designed to be set up once and removed only by an explicit
  `sol uninstall`, never by destroying an environment.
- **An environment** is one disposable target — its network, cluster, database
  and workloads. `sol destroy <target>` removes the environment and is
  designed to leave the installation intact, so redeploying does not redo
  registrar or DNS work.

See [The Sol developer experience](docs/developer-experience.md) for the model,
the [Tutorial](docs/guides/tutorial.md), [Factory Pipeline](docs/architecture/devops-pipeline.md), and [deployment escape hatches](docs/deployment/escape-hatches.md) (per-service `sol.toml` overrides) for the details.

---

## Support and conformance

The contract is `production-single-region/v1`: local, AWS and GCP; OCaml,
TypeScript and Rust; `-svc`, `-worker` and `-fn`. Every AWS and GCP combination is
contracted at the production profile; local is development by design. The table
below is the evidence currently established for each cell, not a support tier
and not a roadmap. The contract and provider realizations are in
[compatibility](docs/deployment/compatibility.md); the guarantee is
[ADR 0009](docs/architecture/adr/0009-one-product-contract.md). Work state is
GitHub Issues, and detailed evidence is under `internal/qualification/`.

**"First-class language" means membership in this contract**, not that every
capability is Production-qualified. Capability status is separate and
evidence-derived: **Experimental** (usable, not conformance-gated),
**Supported** (the documented capability set passes the normative conformance
suite for the named environments) or **Production-qualified** (Supported plus
production-profile evidence). [ADR 0013](docs/architecture/adr/0013-platform-policy-and-language-adapters.md)
defines the ownership boundary and vocabulary; the normative behavior and
initial fixtures are in the [conformance contract](internal/specs/conformance/README.md),
and the sequencing is in the [implementation plan](internal/specs/language-conformance-plan.md).
Until a capability has a conformance result, its status is Experimental; the
evidence table below is the qualification measurement, not the status ledger.

<!-- BEGIN GENERATED: product-status -->
### Workloads

| Workload | Local | AWS | GCP | Evidence | Gap |
|---|---|---|---|---|---|
| OCaml `-svc` | local | live | live | [local](cli/test/golden_path_ocaml.sh), [AWS](internal/qualification/records/2026-10-24-alpha44-aws-production.md), [GCP](internal/qualification/records/2026-10-25-alpha52-gcp.md) | AWS production sequence is alpha.44; GCP is mechanism-only on alpha.52. No GCP production-profile evidence. |
| OCaml `-worker` | local | live | live | [local](cli/test/golden_path_ocaml.sh), [AWS](internal/qualification/records/2026-10-24-alpha44-aws-production.md), [GCP](internal/qualification/records/2026-10-25-alpha52-gcp.md) | AWS production sequence is alpha.44; GCP is mechanism-only on alpha.52. No GCP production-profile evidence. |
| OCaml `-fn` | local | none | none | [local](cli/test/golden_path_ocaml.sh) | The local golden path invokes the deployed CronJob manually; no cloud CronJob scenario exists and the reference app still does not include an fn. |
| TypeScript `-svc` | local | none | live | [local](cli/test/golden_path_typescript.sh), [GCP](internal/qualification/records/2026-10-25-alpha52-gcp.md) | No live AWS scenario; GCP is mechanism-only on alpha.52. The demo pins @sol-fab/svc@0.2.0 while the scaffold pins 0.3.0. |
| TypeScript `-worker` | local | none | live | [local](cli/test/golden_path_typescript.sh), [GCP](internal/qualification/records/2026-10-25-alpha52-gcp.md) | No live AWS scenario; GCP is mechanism-only on alpha.52. The demo pins @sol-fab/svc@0.2.0 while the scaffold pins 0.3.0. |
| TypeScript `-fn` | none | none | none | — | `@sol-fab/fn@0.1.0` and the `fn-ts` scaffold are published; a generated workspace installs and builds. No deployed CronJob scenario yet. |
| Rust `-svc` | partial | none | none | [local](cli/test/rust_framework.sh) | Framework crate and scaffold compile and the lifecycle endpoints were exercised directly; Sol-owned contract reconciliation is available; no local-cluster golden path and no cloud evidence. |
| Rust `-worker` | partial | none | none | [local](cli/test/rust_framework.sh) | Framework crate and scaffold compile; Sol-owned contract reconciliation is available; no local-cluster or cloud evidence. |
| Rust `-fn` | partial | none | none | [local](cli/test/rust_framework.sh) | Framework crate and scaffold compile and the exit/signal path is unit-tested; no local-cluster CronJob or cloud evidence. |

### Lifecycle and observability

| Capability | Local | AWS | GCP | Gap |
|---|---|---|---|---|
| Deploy and update | local | live | live | GCP now establishes a namespace-scoped sol-deploy token per run; live evidence is still required. CI cold-start remains unimplemented. |
| Rollback | partial | none | none | Unit-tested; no live rollback evidence on either cloud. |
| Destroy and verified absence | local | prod | partial | GCP partial-state recovery is open (#1605); local teardown is documented k3d cleanup. |
| Uninstall | partial | none | none | No live installation-removal evidence. |
| Logs, metrics and traces in Grafana | partial | none | none | Grafana OIDC/dashboards are configured and guarded; live login and target telemetry visibility are not yet verified. |
| CI and shipped artifact | partial | partial | partial | The generated workflow is executable in the offline harness; a real cold-start CI run is still missing. |

### Production profile

| Requirement | AWS | GCP | Gap |
|---|---|---|---|
| State, identities and permissions | partial | partial | GCP `sol-deploy` KSA token and repository-scoped publisher grants are merged; live evidence is still required. |
| Immutable artifacts | live | partial | GCP digests have not been exercised on the current head. |
| Postgres HA, backup and restore | partial | partial | GCP Regional HA/deletion protection are configured; failover, backup/PITR and restore bounds are not measured on either provider (#1605). |
| Kafka durability and recovery | partial | partial | RF/acked-loss/consumer-resume evidence is not complete; #1593 blocks AWS delivery observation. |
| Availability and node-loss recovery | none | none | No measured node-loss/recovery evidence. |
| Alert delivery and acknowledgement | none | none | No named receiver/owner has acknowledged a delivered alert. |
| Observability SSO access | partial | partial | TLS+OIDC configuration and guards are in place; live login and dashboard visibility are not yet verified. |

### Serverless and task execution

| Surface | Local | AWS | GCP | Evidence | Gap |
|---|---|---|---|---|---|
| OCaml serverless `-svc` | none | live | live | [AWS](docs/deployment/serverless.md), [GCP](docs/deployment/serverless.md) | Live demo evidence only; no production-profile serverless campaign. Local has no serverless target. |
| OCaml serverless `-fn` | none | live | live | [AWS](internal/qualification/records/2026-10-28-serverless-fn-aws.md), [GCP](docs/deployment/serverless.md) | AWS has a bounded record; GCP is documented live demo evidence without a formal production record. No triggers or dependencies. |
| TypeScript serverless `-svc` | none | none | none | — | No TypeScript serverless -svc live scenario; the live TypeScript serverless work is the -fn probe. |
| TypeScript serverless `-fn` | none | live | live | [AWS](docs/deployment/serverless.md), [GCP](docs/deployment/serverless.md) | Live demo evidence only; no production-profile serverless campaign or formal record. |
| OCaml local tasks | live | none | none | [local](examples/pluto/SERVERLESS.md) | Direct local harness; no deployed -worker scenario in this demo. Not a provider execution mode. |
| OCaml AWS tasks | none | live | none | [AWS](internal/qualification/records/2026-10-29-task-aws-live.md) | Mechanism/live task lifecycle; no production-profile evidence for roles, observability, or recovery. |
| OCaml GCP tasks | none | none | live | [GCP](internal/qualification/records/2026-10-29-task-gcp-live.md) | Mechanism/live task lifecycle; production-profile evidence, redeploy after SA deletion, and push-IAM readiness remain open. |
| TypeScript local tasks | live | none | none | [local](examples/pluto/SERVERLESS.md) | Workspace host over @sol-fab/jobs; no published @sol-fab/task package. |
| TypeScript AWS tasks | none | partial | none | [AWS](examples/pluto/SERVERLESS.md) | Demo SQS/Lambda adapter live-tested; no formal production record or production-profile evidence. |
| TypeScript GCP tasks | none | none | partial | [GCP](examples/pluto/SERVERLESS.md) | Demo Pub/Sub adapter live-tested; no formal production record or production-profile evidence. |

Evidence: `local` = repeatable local test; `live` = deployed and behaviorally
verified; `partial` = some evidence; `prod` = production-profile evidence;
`none` = no qualifying evidence. The contract still applies to every cell;
an evidence cell is a measurement, not a product tier.
<!-- END GENERATED: product-status -->

The table is generated from
[product-matrix.json](internal/qualification/product-matrix.json) by
`internal/ci/check_product_matrix.py`; CI fails when it drifts. There are no
dates or history here: Git history is the history, and the qualification records
are the evidence. "Implemented" is not a synonym for "qualified".

Target-scoped `execution: serverless` evidence is tracked separately in
[serverless.md](docs/deployment/serverless.md). It is part of the v0.1 production
scope under ADR 0011, but the production cells above cover the Kubernetes/local
workloads; serverless and task execution rows are still being added to the
evidence matrix. Inclusion is not a qualification claim.

The evidence cells and capability status are different records. A capability
with a green implementation test but no conformance result is Experimental; a
capability with production evidence but a language gap is not therefore
Supported in that language. Status is recorded with its capability,
environment and evidence revision, and can be withdrawn when the evidence
changes. At the adoption of ADR 0013 the shared conformance suite is being
introduced; the first core harness and adapters are in
[`internal/conformance/`](internal/conformance/README.md), and CI publishes
`conformance-results/<language>-core.json` artifacts. Runtime capabilities
remain Experimental until those results establish Supported for a named
capability and environment; a failing fixture is a finding, not a status
promotion.

Sol is pre-alpha and not yet production-stable for the full contract. The typed
qualification core remains offline MECHANISM-only; the live rows and their
evidence are under `internal/qualification/`. Cloud infrastructure provisioning
and the AWS integration layer are further along than the other cells, which is a
gap in the table rather than a second product tier.

---

## Repository layout

Sol is a platform, a language-neutral application contract, and first-party
framework implementations of that contract. The first level of the repository
is split by audience: `docs/` for people using Sol, `internal/` for people
building it:

```text
sol/
├── cli/         # the `sol` CLI and the platform implementation it drives
├── framework/   # first-party implementations: OCaml and Rust here, TypeScript in sibling repos
├── examples/    # runnable applications that teach the product (start with pluto)
├── docs/        # for people using Sol: guides, reference (the application contract), deployment, architecture
└── internal/    # maintainer machinery: ci, qualification, tooling, fixtures
```

- **Use or manage Sol** → [`cli/`](cli/) and [`docs/reference/`](docs/reference/).
- **Build an application** → [`framework/`](framework/) and [`examples/pluto/`](examples/pluto/).
- **Work on Sol itself** → [contributor guidance](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md).

## Docs

- [The Sol developer experience](docs/developer-experience.md) — the product promise, the first deploy, and what is built versus planned
- [Documentation map](docs/README.md) — what exists, who each page is for, and the documentation roadmap
- [Tutorial](docs/guides/tutorial.md) — full walkthrough, start to finish
- [Contract](docs/reference/README.md) — the language-neutral application contract
- [TypeScript packages](https://github.com/sol-fab/sol-typescript) — the published `@sol-fab/*` packages ([`kafka`](https://github.com/loganbnielsen/sol-kafka), [`obs`](https://github.com/loganbnielsen/sol-obs), `svc`, `worker`, `fn`, `jobs`, `outbox`, `retry`), plus the [`demo_ts`](examples/pluto/app/demo_ts/README.md) showcase
- [Rust framework](framework/rust/README.md) — first-party crates and the [Rust capability inventory](internal/specs/rust-capability-inventory.md)
- [Product Architecture](docs/architecture/product-architecture.md) — factory model, design principles, ownership lanes
- [Platform policy and language adapters](docs/architecture/adr/0013-platform-policy-and-language-adapters.md) — ownership boundaries and capability status across languages
- [Factory Pipeline](docs/architecture/devops-pipeline.md) — what each `sol` command does
- [Deployment escape hatches](docs/deployment/escape-hatches.md) — `sol.toml` reference
- [Developer experience](docs/developer-experience.md) — current product behavior, ownership, and lifecycle
- Build-from-source, running tests, and the full repo layout: [`AGENTS.md`](AGENTS.md)

## License

Apache-2.0 — see [LICENSE](LICENSE). The "Sol" name and logo are covered by
[TRADEMARK.md](TRADEMARK.md), not by that licence. Outside contributions are not
being accepted yet — see [CONTRIBUTING.md](CONTRIBUTING.md).
