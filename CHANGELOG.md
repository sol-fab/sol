# Changelog

Sol is pre-alpha (`~/Code/CLAUDE.md`): no backward-compatibility guarantee, and
breaking changes are made freely when they improve the design. This file
tracks user-visible behavior and API changes worth calling out explicitly,
not a full commit log — see `git log` for that.

## Unreleased

- **Behavior change:** on durable AWS/GCP targets, ordinary Sol-managed application
  values and the generated PostgreSQL DDL/DML passwords are authoritative in AWS
  Secrets Manager or GCP Secret Manager instead of Kubernetes. Applications receive
  provider-backed values as mounted files at `/var/run/sol/secrets` through a
  `SecretProviderClass`; ordinary values are not mirrored into Kubernetes Secrets.
  `Sol_runtime.secret` reads `<KEY>_FILE`, then `SOL_SECRETS_DIR/<KEY>`, then the
  environment variable `KEY`, so existing environment-based consumers keep working.
  Local targets, external secrets and the Kafka authority are unchanged.
- **Behavior change:** image references use one validator,
  `Sol_cli_image_ref.is_digest`, which enforces Docker's repository-name grammar
  and a lowercase `sha256:<64 hex>` digest. Cloud Run now refuses short or
  malformed digests that its earlier suffix check accepted, and release-bundle
  image validation delegates to the same rule instead of carrying a second
  implementation.
- **New:** `sol-task` defines the durable task handler contract shared by the
  local Postgres `sol-jobs` runtime (`sol-task.local`), AWS SQS + Lambda
  (`sol-task.lambda`), and GCP Pub/Sub push + Cloud Run (`sol-task.pubsub`).
  Tasks have a stable `task_id`, application payload and optional idempotency
  key, and handlers return `Ack` or `Retry`; delivery is at-least-once and
  terminal dead-lettering is provider-managed. `sol local task enqueue` inserts
  an envelope into the local queue for development. `sol task aws` and
  `sol task gcp` provide the experimental provider lifecycles (queue/topic,
  handler runtime, ownership record, rollback, destroy); live qualification is
  tracked separately from the fake-provider lifecycle tests.
- **Behavior change:** `sol new workspace` pins the Sol framework packages in the
  generated `*.opam` to the exact revision the CLI was built from, instead of
  `github.com/sol-fab/sol.git#main`. A generated workspace is now reproducible
  and builds without a Sol checkout; the release build refuses a dirty tree, so
  the pin names the revision the release actually contains. To test uncommitted
  framework changes, install the framework from a checkout with
  `platform/local/scripts/prepare-framework-deps.sh`; that changes the local
  switch, not the workspace pin.

- **Breaking (W2):** contract reconciliation is Sol-owned. The declared events in
  `events/<team>/sol.toml` are the authority; `sol contract project` derives the
  language-neutral v1 projection and `sol contract check`/`apply` reconcile it.
  `sol local run`, `sol local deploy` and in-destination `sol deploy` use the
  Sol path. Generated application images no longer build a `contract/run` or
  install `/usr/local/bin/contract`; an in-destination reconciliation Job runs
  the Sol runner with the projection in a ConfigMap, once per target rather than
  once per language. The release binary now also requires `librdkafka1` at
  runtime; the migration-runner and installed-release smoke images include it.
  `sol plan` remains read-only. This replaces the workspace-supplied FEAT-119
  entry point.
- **Fix (W2 qualification):** in-cluster migration and contract Job names now
  carry a per-process/random suffix. Two simultaneous contract reconciliations
  previously could choose the same millisecond-only name and fail one another;
  the qualification now runs both concurrently and keeps one schema version.
- **Fix (W1/TypeScript):** `@sol-fab/obs@0.5.0` parses W3C `traceparent`
  strictly (rejecting malformed fields, reserved-invalid versions, invalid
  flags and all-zero ids) and exposes `injectTraceparent`. `@sol-fab/kafka@0.5.3`
  adopts it with consume-path and resolved-dependency-tree regressions; the
  TypeScript adapter, demo and templates now pin the 0.5 line. The original
  W1 diagnostic baseline remains historical, and the targeted trace reruns
  are separate evidence.
- **Conformance (W1):** `contract.subject_and_registration` is now owned by Sol
  rather than by each language adapter. Language results report it as
  `not_applicable`, and a Sol-level adapter records the evidence by exercising
  projection, subject naming, FULL-before-register ordering, fatal failures
  and the read-only `Kafka_service.Schema.resolve` path. The harness and
  verifier enforce fixture ownership; the four-adapter core baseline is
  recorded separately.
- **Breaking (FEAT-119):** `@sol-fab/kafka` no longer registers at runtime.
  `connectTopic` provisions the topic and resolves the registered schema
  read-only (failing when the declared contract is not registered);
  `registerContract` remains the package's only write path; `runContractCli`
  remains available for callers that use it, but Sol no longer requires a
  workspace projection program. `registerTopic` is removed.
- **Behavior change (BUG-105):** runtime schema registration is removed. `Worker.Make`
  and producer units no longer write to the schema registry: `Kafka_service.register`
  provisions the topic and resolves the declared schema (read-only), failing when the
  contract is not registered. Registration belongs to the deployment lifecycle — Sol
  derives the projection from the declared events and reconciles it before any workload
  is applied, locally or in the destination, so a failure prevents rollout. `sol plan`
  stays read-only and reports a private registry as not observed. `MESSAGE.schema` stays
  the source of truth (nothing is duplicated into the manifest), and the projection format
  is language-neutral.
- **Breaking (FEAT-113):** Kafka message-level retry and application-level
  `Dead_letter` are removed (DEC-021's 2026-09-29 amendment). `Worker.Make_with_retry`,
  `Worker.RETRYABLE_WORKER`, `retry_policy`/`default_retry_policy`,
  `Worker.Retry`/`Worker.Dead_letter`, `Kafka_service.Retry_topics`,
  `consume_partitioned`, `consumer_hooks`/`on_relay_publish`, the
  `X-Sol-Retry-Attempt`/`X-Sol-Retry-At` headers, and the retry-topic relay are
  gone. `Worker.Make` is the single tier, and `handle` returns exactly
  `Ack | Fail`. A `Fail` does not advance the offset, emits
  `sol_worker_messages_total{status="fail"}`, logs, and stops the consumer — a
  contract failure an operator sees, rather than a fact the runtime skipped.
  Independently retryable work belongs in `sol-jobs`, enqueued in the same
  transaction as the state change that caused it (`examples/pluto` and
  `internal/fixtures/venus` show the pattern). The removed
  `kafka_service_retry_topics` module is replaced by `Kafka_service.Dlq`, which
  keeps the group-scoped DLQ naming and decode-failure handling.
- **Behavior change (FEAT-113):** every `Worker.Make` worker now routes a source
  record it cannot decode to the consumer group's DLQ by default
  (`decode_error_policy = Route_to_dlq`). Previously that default belonged only to
  `Make_with_retry`; a plain `Make` worker acked and dropped. `Ack_and_drop`
  remains an explicit opt-in. Decode failures still count on
  `sol_worker_decode_errors_total`.
- **Behavior change (FEAT-113):** `sol_worker_messages_total`'s `status` vocabulary
  shrinks to exactly `ok`, `fail`, `ack_failed`. `retry`, `dead_letter`,
  `relay_published`, and `relay_failed` are gone, and the
  `SolWorkerRelayPublishFailed` and `SolWorkerDeadLetterInflow` alerts are removed
  with them, since their series can no longer occur.
- **New (FEAT-079):** `-fn`'s `sol.toml` gains `scheduled_concurrency`
  (`allow`/`forbid`/`replace`, default `allow`) and `backoff_limit` (default
  `3`), rendered as the deployed `CronJob`'s `concurrencyPolicy` and
  `jobTemplate.spec.backoffLimit`. Both previously had no Sol-level
  representation — `concurrencyPolicy` silently defaulted to Kubernetes'
  `Allow`, and `backoffLimit` was hardcoded to `3`. Omitting either field
  preserves that exact prior behavior.
- **New (FEAT-079):** `sol fn run <domain>/<name> [--target ...]` and `sol
  local fn run <domain>/<name>` manually invoke a deployed `-fn` by creating
  a Kubernetes `Job` from its deployed `CronJob`'s `jobTemplate` — the same
  execution definition a scheduled run would use. Not constrained by
  `scheduled_concurrency`, which only governs overlap between the CronJob
  controller's own scheduled runs.
- **Behavior change (BUG-031):** `-fn`'s generated `CronJob` now honors
  `sol.toml`'s `cpu`/`memory` fields, which were previously parsed but
  silently discarded in favor of hardcoded values. For a `-fn` app that
  does not set `cpu`/`memory`, the generated `resources.limits` changes
  from `250m`/`256Mi` to `100m`/`128Mi` — now equal to `resources.requests`,
  matching `-svc`/`-worker`'s existing convention (no request-to-limit
  multiplier) instead of preserving the old, undocumented 2.5x/2x ratio.
- **Breaking (FEAT-078):** `Worker.WORKER` is now Ack-only — `handle` returns
  `ack_outcome` (`Ack` only), not the full `outcome`. A worker whose `handle`
  needs to return `Retry`/`Dead_letter` must implement the new
  `Worker.RETRYABLE_WORKER` module type instead and run under the new
  `Worker.Make_with_retry` functor, which requires an explicit
  `~retry_strategy` — there is no implicit default. `Kafka_service.default_retry_strategy`
  is removed, and `Kafka_service.consume_partitioned`'s `~retry_strategy` is
  now a mandatory argument. This closes the failure mode where a missing
  retry strategy was discovered only the first time a message failed to
  process (a poison-message crash/redelivery loop), by making it a compile
  error instead.
- **Breaking:** `Kafka_service.retry_strategy`'s `Retry_topics` case now
  carries a full `Kafka.Consumer.retry_policy` (`base_delay_s`, `max_delay_s`,
  `max_attempts`, `jitter_ratio`) instead of a bare `{ max_attempts : int }`.
  `In_memory` and `Retry_topics` now share one retry-policy vocabulary.
- **Behavior change:** `Retry_topics`'s retry backoff used to be a hardcoded,
  unjittered `min(1.0 * 2^n, 600.0)`. It is now
  `base_delay_s * 2^(attempt-1)`, jittered by `jitter_ratio` and clamped to
  `max_delay_s` — the same computation `In_memory` uses
  (`Kafka.Consumer.backoff_s`, from the `kafka-eio` package's own `0.3.0`).
  A `retry_policy` with `jitter_ratio = 0.0` and the old constants
  (`base_delay_s = 1.0`, `max_delay_s = 600.0`) reproduces the old schedule.
- **Behavior change:** under `In_memory`, a handler's `Dead_letter` no longer
  acks-and-drops the message. `In_memory` has no DLQ to route it to, so it
  now fails closed — the message is left unacknowledged and treated as a
  terminal failure, exactly like an exhausted retry budget. `Retry_topics`'s
  `Dead_letter` handling (route to the DLQ, ack only after that publish
  succeeds) is unchanged.
- `kafka-eio` bumped to `0.3.0`: `Kafka.Consumer.retry_policy` gains
  `jitter_ratio`; `consume_partitioned`'s backoff is jittered; the pure
  `Kafka.Consumer.backoff_s` computation is exposed for direct testing. See
  `~/Code/kafka-eio/CHANGES.md`.
