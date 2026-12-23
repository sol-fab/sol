# Compatibility contract — `production-single-region/v1`

This is the exact supported set for the one product contract described in
[ADR 0009](../architecture/adr/0009-one-product-contract.md). It covers local
development, the AWS and GCP Kubernetes production targets, and the AWS and GCP
target-scoped serverless execution modes, in OCaml and TypeScript, for `-svc`,
`-worker`, `-fn`, and the durable-task library. Rust is also a first-class
language in the application contract for `-svc`, `-worker`, and `-fn`; Rust
remains pre-qualification and is not yet in the production admission set. ADR
0011 places serverless and the provider task lifecycles inside the v0.1
production scope; their evidence gates are recorded below.

**The contract applies to every combination.** A target that selects the profile
and resolves outside the set below fails preflight before anything is mutated;
there is no "accepted but unverified" outcome (DEC-026 §4).

The production preflight admits both contracted providers (AWS and GCP) and the
production-profile languages (OCaml and TypeScript). Rust is a first-class
language in the contract but remains pre-qualification and is not yet admitted
by the production preflight. Evidence status is tracked separately in the
README's
[Support and conformance](../../README.md#support-and-conformance) table; a
cell that is `live`, `partial`, or `none` is missing qualification evidence, not
a different support tier and not a preflight refusal.

## v0.1 contract freeze

Status: frozen for v0.1 on 2026-10-29 under ADR 0009 and
[ADR 0011](../architecture/adr/0011-production-serverless-and-tasks.md). The
profile identity and the supported set are the release boundary; changing
either requires a new profile version rather than an implicit expansion.

The v0.1 **production claim** is local development plus the AWS and GCP
production profile, in OCaml and TypeScript, for `-svc`, `-worker`, and `-fn`,
plus:

- AWS and GCP target `execution: serverless` for `-svc` and `-fn`;
- durable tasks through `sol-task.local` hosted by a `-worker`, and through the
  standalone `sol task aws` and `sol task gcp` lifecycles.

`-worker` remains the Kafka/Postgres primitive. There is no serverless
`-worker` mapping: SQS/Pub/Sub are task delivery mechanisms, not Kafka
substitutes. Target-scoped `sol deploy` still creates no task queues or
triggers; task resources remain owned by the standalone task lifecycle.

The following are **not implied** by the production scope; they are explicit
v0.1 limitations, not deferred primitive support:

- serverless triggers, schedules, event sources, and `uses:` dependencies;
- a target-scoped task lifecycle or a universal queue abstraction;
- a serverless `-worker` mapping.

BYO as a production target, the hosted factory floor, a central
cross-environment observability plane, and an availability SLA remain outside
v0.1.

### Admission and release gate

A provider/language/execution combination is production-qualified only when all
of the following hold:

- the README product matrix has a `prod` cell for every workload and execution
  mode in that combination, not `live` or `partial`;
- the execution-mode and task rows are represented in the matrix and provider
  qualification matrices, not only in demo documentation;
- every lifecycle row required by the production profile has live evidence,
  including deploy, execution/invocation, rollback, uninstall, destruction, and
  independently verified absence;
- every production-profile row has live evidence, including database recovery,
  Kafka durability, availability, alert delivery, and observability access;
- the security and observability gates in the qualification matrix pass for
  serverless and provider task resources, including execution roles, push
  identities, resource ownership, log acceptance, and dead-letter inspection;
- the installed candidate passes the AWS and GCP campaigns on the same harness
  revision, and the release policy can read and verify the resulting records.

The current non-`prod` cells in the README matrix are open v0.1 gate items, not
evidence that a lower support tier is acceptable. The matrix now includes an
execution section for serverless and provider-task surfaces; those rows exist,
but none is `prod` yet. Release promotion is blocked independently: the policy
currently refuses before reading qualification assets.

Known blocker classes include the AWS/GCP preflight evidence gate (it admits only
AWS and OCaml today), missing serverless/task matrix rows and preflight
admission, cloud rollback/uninstall/observability evidence, database and Kafka
recovery, availability and alert delivery, the missing TypeScript local task
runtime, GCP deploy-time push-IAM propagation, and release promotion. The GCP task lifecycle now owns a pull subscription on
its dead-letter topic, so exhausted tasks are inspectable without an operator
creating provider resources. The evidence rows are generated from
`internal/qualification/product-matrix.json`; the release gate is in
`internal/tooling/release/README.md`.

This page records the contract and its evidence gates. It does not by itself
assign user-facing capability status: **Experimental**, **Supported** and
**Production-qualified** are derived from conformance and qualification
evidence as defined in [ADR 0013](../architecture/adr/0013-platform-policy-and-language-adapters.md).
A language being in the contract is not a claim that every capability is
Supported. The initial normative fixtures are under
[`internal/specs/conformance/`](../../internal/specs/conformance/README.md).

## Guarantee layers

- **Functional:** the same workspace, `sol.yml`/`sol.toml` and code work
  unchanged; the same commands and primitive behavior; the same telemetry
  vocabulary and failure semantics.
- **Lifecycle:** build from the shipped artifact, deploy, update, migrate, roll
  back, destroy, verify absence; release records, secrets and grants.
- **Production profile:** the provider-neutral requirements are observed with
  each provider's native capabilities — state and identities, immutable
  artifacts, Postgres HA/backup/restore, Kafka durability, availability and
  recovery, credentials, alert delivery, control-state recovery and independent
  absence.

Production-profile conformance is configuration and measured recovery evidence,
not an end-to-end availability SLO. Sol does not promise an availability
percentage. The numeric bounds in the qualification matrix are targets to
measure.

## Contract combinations

| Environment | OCaml | TypeScript | Rust |
|---|---|---|---|
| local (`sol local deploy`, `sol local run`) | `-svc`, `-worker`, `-fn` | `-svc`, `-worker`, `-fn` once `@sol-fab/worker@0.2.0` and `@sol-fab/fn@0.1.0` are published | `-svc`, `-worker`, `-fn` (pre-qualification) |
| AWS (`aws/<region>` target) | `-svc`, `-worker`, `-fn` | `-svc`, `-worker`, `-fn` once the TypeScript packages are published and the generated-workspace/live evidence lands | `-svc`, `-worker`, `-fn` once registered and qualified |
| GCP (`gcp/<region>` target) | `-svc`, `-worker`, `-fn` | `-svc`, `-worker`, `-fn` once the TypeScript packages are published and the generated-workspace/live evidence lands | `-svc`, `-worker`, `-fn` once registered and qualified |

Local is development by design. AWS and GCP Kubernetes targets and both
serverless execution modes are contracted at the production profile. BYO is a
development/experimental driver, not a production target.

`-fn` has two trigger contracts. A scheduled `-fn` is a run-once execution
primitive: on Kubernetes it is a CronJob that can run on a schedule or be
invoked manually as a Job created from the CronJob; on an AWS target with
`execution: serverless` it is a Lambda function invoked on demand, using the
`Fn.Lambda` runtime contract; on GCP it is a Cloud Run Job execution. An HTTP
`-fn` declares `http_path` and an explicit `http_exposure` and is a long-running
single handler: a Kubernetes Deployment + Service (+ Ingress when public), an
AWS Lambda behind one target API Gateway (public only), or a GCP Cloud Run
service behind one target API Gateway for public exposure (internal functions
stay on private Cloud Run ingress). Public functions in one target share one API
endpoint and own distinct `http_path` routes. Internal exposure keeps the
workload-identity check and is refused on AWS because a Lambda HTTP endpoint is
publicly reachable. It is not a Kafka worker. The
serverless execution modes are part of the v0.1 production scope under ADR 0011;
their evidence and remaining gates are recorded in
[`serverless.md`](serverless.md).

A target's observability is one Grafana, reachable at a TLS-protected URL and
gated by OIDC. Anonymous access is disabled; Google OIDC is the default and any
standard OIDC provider is configurable at the target level. The deploy reports
the URL, and the dashboards must show the target's real logs, metrics and
traces. This is a per-target boundary; a central cross-environment observability
plane is outside this contract. The platform requires TLS+OIDC SSO for every
installed Grafana and guards the anonymous/admin shape; live login and dashboard
verification remain the qualification evidence.

## Pinned inputs

The inputs below are pinned in the repository, not floating. A workspace consumes
the framework from workspace-owned, immutable opam/npm versions (DEC-025); it
does not need `$SOL_HOME` or a Sol source checkout to build.

| Input | Supported | Pinned in |
|---|---|---|
| Sol CLI | the built `sol --version` value (`git describe --tags --always --dirty` at build) | `cli/bin/dune` |
| OCaml | `>= 5.4.0` (qualified on 5.4.1) | `dune-project`, `sol-*.opam` |
| Node | `>= 20` (the `@sol-fab/*` packages' engine floor) | the workspace and package manifests |
| Kubernetes (EKS) | 1.36 | `platform/cloud/aws/cluster/variables.tf` (`kubernetes_version`) |
| Kubernetes (GKE) | `REGULAR` release channel; the exact version is observed at run time and is not yet a pinned qualification input | `platform/cloud/gcp/cluster/main.tf` (`release_channel`) |
| Provider module | AWS and GCP (`platform/cloud/aws/cluster/`, `platform/cloud/gcp/cluster/`) | `Sol_cli_provider_capabilities`, the provider roots |
| Secrets Store CSI (AWS) | EKS add-on `aws-secrets-store-csi-driver-provider` `v3.1.4-eksbuild.3`; rotation polling 2m; selected for Kubernetes 1.36 | `platform/cloud/aws/cluster/main.tf` |
| Secret Manager add-on (GKE) | cluster add-on enabled with a 2m rotation interval; requires `secretmanager.googleapis.com` enabled and Workload Identity | `platform/cloud/gcp/cluster/main.tf` |
| cert-manager chart | v1.14.4 | `platform/cloud/modules/platform/main.tf` |
| ingress-nginx chart | 4.10.1 | `platform/shared/components.json` (`versions`) |
| Argo CD chart | 6.7.3 | `platform/cloud/modules/platform/main.tf` |
| Redpanda chart | 26.1.11 | `platform/shared/components.json` (`versions`) |
| PostgreSQL chart | 18.8.17 | `platform/shared/components.json` (`versions`) |
| Loki chart | 18.12.1 | `platform/shared/components.json` (`versions`) |
| Grafana chart | 13.2.1 | `platform/shared/components.json` (`versions`) |
| Alloy chart | 1.12.1 | `platform/shared/components.json` (`versions`) |
| Tempo chart | 2.3.0 | `platform/shared/components.json` (`versions`) |
| Prometheus chart | 25.20.1 | `platform/shared/components.json` (`versions`) |
| TypeScript framework | `@sol-fab/svc` 0.3.0, `@sol-fab/worker` 0.2.0, `@sol-fab/fn` 0.1.0, `@sol-fab/kafka` 0.5.3, `@sol-fab/obs` 0.5.0, `@sol-fab/jobs` 0.1.2, `@sol-fab/outbox` 0.2.0, `@sol-fab/retry` 0.1.0 | the workspace manifests; all are published on npm |
| Rust framework | `sol-obs`, `sol-retry`, `sol-kafka`, `sol-svc`, `sol-worker`, `sol-fn` at the Sol revision (pre-alpha; not yet published to crates.io) | the workspace unit's `Cargo.toml`, by immutable git revision |
| Rust | `>= 1.88`; generated Dockerfiles pin the toolchain at 1.90.0 | the generated `Dockerfile`; ADR 0012 |
| TypeScript `-fn` | `@sol-fab/fn` 0.1.0 is published; a generated workspace installs and builds, but no CronJob scenario has run | tracked in the README support table |
| Workspace framework deps | per-workspace immutable pins (DEC-025) | the workspace's `dune-project`, `*.opam`, `package-lock.json` |

Provider-backed application secrets are mounted by the Secrets Store CSI driver and the
provider's own Secret Manager. Their live behavior — pod-identity authorization, file refresh
after a rotation, and absence after deletion — is qualification work (#1118, #1360), not a
claim established by the pinned versions above.

`dev` runs the same charts at single-replica scale, so the component versions
above are the ones local development exercises too. The shared charts' versions
are declared once in `platform/shared/components.json`; both the local platform
and the production module project them from that one declaration, so there is
nothing to drift. The production-only charts (cert-manager, Argo CD) stay pinned
in the module.

## Current evidence gaps

These are gaps in the evidence table, not exclusions from the contract:

- GCP now has a namespace-scoped `sol-deploy` ServiceAccount token identity;
  live evidence of its use is still required.
- GCP managed Kafka and partial-state teardown are unverified (#1603, #1605).
- TypeScript function and worker readiness are published
  (`@sol-fab/worker@0.2.0`, `@sol-fab/fn@0.1.0`); a generated workspace installs
  and builds. No live CronJob or worker-readiness scenario has run yet.
- Rust is local-only evidence: the framework crates and scaffolds build and
  Sol-owned contract reconciliation is available, but there is no local-cluster
  golden path yet, and Rust has no cloud or production-profile evidence
  (`internal/specs/rust-capability-inventory.md`).
- AWS's independent Kafka delivery observation is blocked (#1593).
- Per-target Grafana TLS+OIDC configuration is implemented and guarded; live
  login and dashboard visibility remain the qualification evidence.
- Both providers are declared production-qualified under the redefined
  profile (ADR 0009), including TypeScript; full production-profile live
  evidence (Postgres failover/restore, availability, alerts, GCP profile) is
  still tracked by #1725 and #1727.

A target that needs an unproven cell is not yet conformant; the README table says
which cell, and the linked issue says why. This is not a lower product tier.

## Provider realizations

The contract is the guarantee; the implementation is provider-native:

| Guarantee | AWS | GCP |
|---|---|---|
| Compute | EKS managed node group | GKE (REGULAR release channel) |
| Database | RDS PostgreSQL, Multi-AZ in the production profile | Cloud SQL PostgreSQL, Regional HA and deletion protection in the production profile; failover/restore evidence pending |
| Registry | ECR, one repository per workspace/unit | Artifact Registry, one repository per cluster |
| DNS | Route 53 delegated zone | Cloud DNS delegated zone |
| State | S3 + DynamoDB lock | GCS + native state locking |
| Identities | provisioner, cluster-access, deploy, operator, publisher roles (OIDC) | provisioner impersonation, `sol-deploy` KSA token identity, repository-scoped publisher; live evidence pending |
| Secrets | Secrets Manager / Kubernetes Secrets | Secret Manager / Kubernetes Secrets |

These are implementation differences. A difference becomes user-visible only
through an explicit provider-difference entry.

## Provider-difference register

No user-visible guarantee difference is approved. A proposed difference must
name the guarantee, the provider behavior, the workaround and the profile
version; "not implemented yet" is a gap, not an entry.

## Operator-supplied External Secrets Operator

External authority values are delivered by ESO, which Sol neither installs nor
upgrades, so ESO is not part of the pinned set above. Sol renders
`external-secrets.io/v1`; that API was introduced in ESO v0.16, and v0.17 stopped
serving the older `v1beta1` API. The v0.16 requirement is an API-compatibility
floor, not an upgrade-support range.

Direct deploy, rollback and `sol secret status` share one readiness predicate:
`Ready=True` with reason `SecretSynced` and a generation-bound
`status.syncedResourceVersion` whose prefix is `metadata.generation`. Missing,
unrecognized or lagging evidence is refused as not ready. Re-run the
external-secrets qualification with the new ESO/controller version after an
upgrade; the live evidence owner is
[`internal/qualification/external-secrets/README.md`](../../internal/qualification/external-secrets/README.md).

## Scope

One exact supported set is sufficient for maturity A. N/N-1 upgrades, skew
policy, fleet waves and broad provider matrices are out of scope; adding a
second supported set is a later, explicit decision. A central cross-environment
observability plane and an end-to-end availability SLA are outside this
contract.
