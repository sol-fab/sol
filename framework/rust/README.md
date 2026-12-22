# Rust framework

Rust is a first-class Sol application language (ADR 0010). The first-party
crates live here and form a Cargo workspace rooted at the repository's
`Cargo.toml`.

| Crate | What it supplies |
|---|---|
| `sol-obs` | Semantic workload identity from `SOL_*`, W3C `traceparent` propagation, metric vocabulary/registry, structured stdout logs and the Loki push shape. |
| `sol-retry` | One bounded, jittered, non-blocking operation-retry policy vocabulary. |
| `sol-kafka` | Typed topic contracts, the Confluent wire format, schema-registry policy (read-only runtime; FULL-then-register helper), topic provisioning and guards, the canonical DLQ name, and producer/consumer configuration over `rdkafka`. |
| `sol-svc` | The `-svc` lifecycle, `/healthz`, `/readyz`, `/metrics`, request metrics, default workload-identity authentication, and peer-call helpers. Axum is re-exported from here. |
| `sol-worker` | The `-worker` Kafka consumer loop with `Ack \| Fail`, DLQ routing, per-message metrics and bounded shutdown. |
| `sol-fn` | The run-once `-fn` primitive: exit codes 0/1/130, signals, and Pushgateway metrics. |

The authoritative scope and the current gaps are
[`internal/specs/rust-capability-inventory.md`](../../internal/specs/rust-capability-inventory.md).
The cross-language contract is
[`internal/specs/framework-conventions.md`](../../internal/specs/framework-conventions.md).
Capability status follows
[ADR 0011](../../docs/architecture/adr/0011-platform-policy-and-language-adapters.md):
Rust runtime capabilities are Experimental until the language-neutral
conformance suite reports on them.

Generated workspaces pin these crates by git revision, like the OCaml
workspace pins its opam packages. They are not yet published to crates.io.

The crates use the same `librdkafka` transport as the OCaml framework; the
`rdkafka-sys` binding is pinned to the 2.3 line. Build environments need
`pkg-config` and `librdkafka-dev` (and `libssl-dev`).
