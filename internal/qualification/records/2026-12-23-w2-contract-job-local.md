# Run record — W2 in-cluster contract reconciliation Job on k3d (2026-12-23)

**Outcome:** PASS for the local behavioral qualification of Sol's in-cluster
contract reconciliation Job. This is not production qualification.

The run exercised the production in-destination reconciliation path
(`Sol_cli_contract.reconcile_in_destination`) against a disposable k3d cluster
and a real Redpanda schema registry. It establishes that the Sol-owned runner
image, projected ConfigMap, Job lifecycle, registry compatibility behavior,
idempotent registration, failure reporting, retry, and concurrent
reconciliation behave as intended on Kubernetes. Manifest correctness is
covered separately by the inline tests; this record is the live Kubernetes
observation.

## Run identity

| Field | Value |
|---|---|
| Sol revision | `56996e62c8d1abf7c7e10ffe9dd528d2c12eaf85` |
| Working tree | clean at run start; evidence was copied afterwards |
| Sol version | `v0.1.0-alpha.44-53-g56996e62` |
| Cluster / context | `sol-w2-contract` / `k3d-sol-w2-contract` |
| Namespace | `contract-qual` |
| k3d | `v5.6.0` |
| Docker | `29.5.3` |
| kubectl | `v1.29.0` |
| Kernel | `6.6.87.2-microsoft-standard-WSL2 x86_64` |
| Redpanda image | `docker.redpanda.com/redpandadata/redpanda@sha256:9e83cfa99278f30d0133271c26bf670cd69c94ffa6ba0b42830dd0c3bd9dcfd9` |
| Sol runner image | `sol-contract-runner:w2-qual`, built from the same Sol binary and imported into k3d |
| Started / finished (UTC) | `2026-12-23T15:29:03Z` / `2026-12-23T15:30:12Z` |
| Raw evidence | `/home/lbendtly/Code/tmp/w2-contract-qual-final-clean/` (outside the repository) |
| Committed evidence | this directory |

The ambient kubeconfig context remained untouched. The harness used a temporary
kubeconfig extracted with `k3d kubeconfig get` and passed the
`k3d-sol-w2-contract` context explicitly.

### Environment prerequisites observed

- The Docker Desktop Linux VM initially had `fs.aio-max-nr = 65536`. Redpanda's
  Seastar startup requires at least 66559 and crash-looped until the Docker
  Desktop VM limit was raised to 1048576 with
  `wsl.exe -d docker-desktop -- sysctl -w fs.aio-max-nr=1048576`. The
  qualification script checks this prerequisite and raises the limit when
  needed; this is a Docker/Redpanda environment requirement, not a Sol defect.
- Docker Desktop was started for the run. Docker CLI integration was already
  configured for Ubuntu.

## Method

The reproducible harness is
[`internal/qualification/local/contract-job-qual.sh`](../local/contract-job-qual.sh),
with the OCaml helper
[`contract_job_qual.ml`](../local/contract_job_qual.ml). The helper calls the
production `Sol_cli_contract.reconcile_in_destination` with a local plaintext
Kafka binding, so the Job document, ConfigMap projection, name generation,
submission, wait, failure evidence, and success cleanup are production code.

The run:

1. Created a disposable k3d cluster and deployed a single-node Redpanda service
   with its schema registry in namespace `redpanda`.
2. Built the Sol runner image from the current Sol binary using
   `internal/tooling/release/migration-runner.Dockerfile` and imported it into
   k3d.
3. Generated an actual workspace with `sol new workspace contractqual`, then
   generated `projection-good.json` with `sol contract project`.
4. Copied that workspace and changed `amount_cents` in the declared schema from
   `integer` to `string`; `sol contract project` produced
   `projection-bad.json` for the same topic.
5. Ran the production Job path with the good projection, repeated it, ran the
   incompatible projection, retried the good projection, and ran two good
   reconciliations concurrently.
6. Queried the schema registry after each registration/failure/retry and
   verified the subject set, `FULL` compatibility, and registered versions.
7. Removed the retained failed Job and its ConfigMap after capturing evidence,
   then deleted the cluster and verified both cluster and containers were
   `ABSENT`.

## Results

| Case | Observed | Evidence |
|---|---|---|
| First reconciliation, good projection | Job succeeded; subject `contractqual-payments-charges-value` exists, compatibility `FULL`, versions `[1]` | `job-good-1.out`, `registry-check-good-1.log` |
| Repeated reconciliation | Job succeeded; same subject, still versions `[1]` | `job-good-2.out`, `registry-check-good-2-idempotent.log` |
| Incompatible projection | Job failed; registry returned HTTP 409 with `TYPE_CHANGED` and `compatibility: FULL`; the failed Job was retained for inspection; registry versions remained `[1]` | `job-bad.out`, `failed-jobs.txt`, `failed-*.logs`, `registry-check-after-bad.log` |
| Retry with the good projection after failure | Job succeeded; registry remained versions `[1]` | `job-retry-good.out`, `registry-check-retry-good.log` |
| Two concurrent good reconciliations | Both jobs succeeded; registry remained versions `[1]` | `job-concurrent-a.out`, `job-concurrent-b.out`, `registry-check-concurrent.log` |
| Cleanup and teardown | No Sol contract Job remained after cleanup; cluster `ABSENT`, containers `ABSENT` | `jobs-after-cleanup.txt`, `teardown-verdict.txt` |

The good and bad projections are preserved as `projection-good.json` and
`projection-bad.json`; both target `contractqual-payments-charges`, and only
the `amount_cents` property type changed.

## Finding fixed before the clean run

An earlier exploratory concurrent run exposed a real naming defect: the Job and
ConfigMap names were derived only from `Unix.gettimeofday () *. 1000.`, so two
reconciliations started in the same millisecond chose the same names. One
process failed with `AlreadyExists` for
`configmaps "sol-contract-files-1798039140490"`, while the other waited for 300
seconds on a Job it had not uniquely created. The pre-fix outputs are retained
as `finding-prefix-concurrent-a.out` and `finding-prefix-concurrent-b.out`.

The fix in commit `0ca75e61` adds the process id and a random component to the
run id and adds a rapid-generation regression test. The clean run above at
`56996e62` includes that fix and both concurrent reconciliations succeeded.

## Scope and non-claims

- This is local behavioral evidence on k3d with an in-cluster Redpanda and a
  plaintext local Kafka binding. It is not production-profile qualification.
- It did not exercise TLS/SASL Kafka, private CA delivery, a cloud target, the
  full `sol deploy` target lifecycle, or application-image rollout.
- It did not separately fault-inject an unreachable schema registry or a
  multi-event partial registration. The compatibility rejection, retained
  failed Job, and successful retry are the failure-path evidence.
- The schema compatibility-before-registration order is covered by the
  fake-registry CLI test; this run observed the resulting `FULL` configuration
  and verified it through the live registry.
- The `gcloud` static-interface check was independently closed in this
  environment by installing Google Cloud SDK 596.0.1 locally; with that tool on
  `PATH`, `internal/tooling/scripts/verify.sh static` passed all 125 members.
  The full output is in `static-verify-gcloud.txt`. That is separate from this
  local Kubernetes qualification.
