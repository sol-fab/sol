# Rust framework capability inventory

**Date:** 2026-12-22
**Status:** initial implementation, pre-qualification
**Scope:** the language-neutral Sol framework contract as implemented by the
Rust crates under `framework/rust/`. The contract index is
[`framework-conventions.md`](framework-conventions.md); the crate sources and
tests are the implementation.

Parity is **capability and behavioural** parity, not implementation parity.
The verdict vocabulary is the one the TypeScript inventory uses:
`implemented`, `already equivalent`, `partial`, `not implemented`,
`intentionally deferred`, `not applicable`. Every row has a verdict; a gap is
recorded here, not hidden behind an unqualified claim.

These verdicts are implementation progress, not capability status.
[ADR 0011](../../docs/architecture/adr/0011-platform-policy-and-language-adapters.md)
defines the separate, evidence-derived status vocabulary. Until the shared
[conformance suite](conformance/README.md) reports on Rust, its runtime
capabilities are Experimental regardless of the verdict in this table.

## Verdicts

| # | Convention | Verdict | Where it lives / what is missing |
|---|---|---|---|
| 1 | Discovery and build | already equivalent | `language: rust` in `sol.yml`; unit discovery is CLI-owned and language-neutral. `sol new --language rust` writes the Cargo unit; `sol local run` builds and launches it. |
| 2 | Lifecycle: `-svc` | implemented | `sol-svc`: `PORT` (default 8080), `/healthz`, `/readyz` (503 once shutdown begins), shutdown delay then bounded drain; `SIGTERM`/`SIGINT` handled. |
| 3 | Lifecycle: `-worker` | implemented | `sol-worker`: create/register/consume, clean stop on `SIGTERM`/`SIGINT`, `/metrics`, `/readyz` (joined) and `/livez` (recent poll) on the metrics port, and `on_ready` at partition assignment. |
| 4 | Lifecycle: `-fn` | implemented | `sol-fn`: run once, exit 0 on success and non-zero on failure, 130 on `SIGTERM`/`SIGINT`; metrics pushed to the Pushgateway when configured. |
| 5 | Kafka wire format | implemented | `sol-kafka::encode_wire` / `decode_wire`: magic `0x00`, big-endian schema id, JSON payload. |
| 6 | Schema registry | partial | Runtime `check_compatibility` (FULL subject) and read-only `resolve` are implemented in `sol-kafka`, and `register` implements FULL-then-register. Missing: Sol-owned contract reconciliation (W2 of the plan); while deployment still expects a workspace-supplied `contract/run`, a Rust-only workspace has no delivered registration step. The fix is the platform workstream, not a Rust runner. |
| 7 | Partitioning and key | implemented | `MessageContract::key`; topic created at the declared partition count with the declared replication factor; a larger existing count or insufficient replication is refused. |
| 8 | DLQ | implemented | `Ack \| Fail`; `Fail` leaves the offset uncommitted and stops the consumer; decode failures are counted on `sol_worker_decode_errors_total` and routed raw to `<source>.<canonical-group>.dlq` with the original key and headers plus `X-Sol-Decode-Error` and `X-Sol-Origin-Group`; the source is acknowledged only after the DLQ publish succeeds. There is no message-level retry. |
| 9 | Trace propagation | implemented | W3C `traceparent` is read from HTTP and Kafka headers and written on produced messages and peer calls (`sol-obs`, `sol-kafka`, `sol-svc::Peer`). Span export to Tempo is not implemented; that is an observability gap, not a propagation gap. |
| 10 | Metric names and labels | implemented | `sol_svc_requests_total{method,route,status_class}`, `sol_svc_request_duration_seconds{method,route}`, `sol_worker_messages_total{status}` with exactly `ok`/`fail`/`ack_failed`, `sol_worker_message_duration_seconds`, `sol_worker_decode_errors_total`, `sol_fn_invocations_total{status}` and `sol_fn_duration_seconds`. Route labels normalise Axum `{id}` to `:id`. |
| 11 | Config and secrets | already equivalent | Environment variable names are the contract; `KAFKA_SECURITY_PROTOCOL` is required and has no default; `sol-kafka` reads the brokers, registry, admin API and transport settings. Application code reads its own declared values with `std::env`. |
| 12 | Semantic workload identity | partial | `sol-obs` reads the six `SOL_*` variables, prefers `SOL_SERVICE` over the caller service and renders them into stdout logs and Loki stream labels. Missing: OTLP resource attributes / Tempo export (no Tempo exporter crate yet). |
| 13 | Operation-level retry | implemented | `sol-retry`: the same four-field policy vocabulary and defaults, jittered capped backoff, exhaustion returns the last error, and dropping the future cancels the retry. |
| 14 | Auth | partial | Workload identity is implemented: trusted issuer (from the target projection), OIDC discovery and JWKS, issuer/audience/exp/nbf validation with no clock-skew allowance, `sub` mapping to the declared `SOL_CALLED_BY` unit, 401 vs 403, and internal routes require it by default. Missing: user-JWT and API-key route auth, and ES512 (the selected JWT crate does not expose it). |
| 15 | Synchronous peer calls | implemented | `sol-svc::Peer` derives `<CALLEE>_URL` / `<CALLEE>_TOKEN_FILE`, uses the projected token and never downgrades to the shared key without the local opt-in, and attaches `traceparent`; `sol contract generate` writes typed peer helpers. NetworkPolicy rendering is language-neutral. |
| 16 | Job semantics | not implemented | No `sol-jobs` Rust crate; the Postgres leased job contract is not available in Rust. |
| 17 | Transactional publication | not implemented | No `sol-outbox` Rust crate; state + publication intent in one transaction is not available in Rust. |
| 18 | Env access | already equivalent | Variable names are the contract; `std::env` is the access path. |
| 19 | Consumer idempotency | not applicable | Application-owned, as in every language. No Rust reference application yet demonstrates it. |
| 20 | Contract declaration → generated binding | partial | `sol contract generate` writes `app/<team>/contract/src/<team>_contract.rs` with topic, schema, partitions and key field, and writes `src/peer_bindings.rs`. The workspace-level projection/reconciliation program is the Sol-owned W2 workstream, not a Rust binding gap. |

## Verified locally

- `bash cli/test/rust_framework.sh` runs the checks below and compiles a
  freshly scaffolded `-svc`, `-worker` and `-fn` against the local crates.
- `cargo test --workspace` (wire format, DLQ canonical names and punctuation
  variants, identity variables, traceparent parse/inject, retry policy,
  auth projection and header parsing, fn exit behaviour).
- `sol new svc|worker|fn --language rust` scaffolds and the generated units
  compile against the local framework crates.
- The generated `-svc` binary serves `/healthz`, `/readyz`, `/metrics` and the
  external route; `/readyz` turns 503 after `SIGTERM` and the process exits 0
  after the shutdown delay.
- `sol local run` launches the generated Rust service as a native process.

## Not yet qualified

Local-cluster and cloud deployment, contract registration, worker readiness,
the full observability path, and production-profile conformance have no Rust
evidence yet. The README evidence table marks the Rust cells accordingly.
