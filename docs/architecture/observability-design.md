# Observability architecture

Sol makes application telemetry usable in the infrastructure it deploys. The
application contract and first-party framework emit stable workspace, domain,
service, primitive, and release identity; the platform configures collection and
storage for the selected backend. Users retain the operational interface of
that backend.

Sol is responsible for the telemetry wiring needed by a working application and
for validating declared alert-delivery requirements during deployment
preflight. It does not provide routine commands for querying logs, opening
Grafana views, or inspecting service health after deployment. Use Grafana,
Loki, Prometheus, Kubernetes, and provider tooling for those tasks.

## Identity

Workload manifests and runtime configuration share the same bounded application
identity: workspace, environment where applicable, domain, service, primitive,
and release. Collectors may add infrastructure facts such as namespace, pod,
node, or region; they do not replace the application identity.

The release identifies an immutable application state. It is useful for
correlating a deployment with telemetry, but it is not a metrics label, because
that would create an unbounded time-series dimension. Sol keeps no separate
deployment-attempt history; the release record is the durable deployment record.

## Metric vocabulary

Sol owns the cross-language metric vocabulary: names, types, units, required
labels, allowed label values and label precedence. The runtime package owns
emission of observations; collector configuration, scrape cadence, retention
and backend routing remain operator concerns. A complete vocabulary is not
evidence that a runtime emits it, and collection or routing requirements are
not runtime-conformance requirements unless they are part of this contract.

Metrics belong to capabilities. `svc`, `worker` and `fn` are required
capabilities; `jobs` and `outbox` are capability-specific and apply only when
the application uses that capability. Within a capability, a metric is either
required or optional: `sol_worker_assigned_partitions` is optional, while the
other metrics below are required when their capability is present.

| Metric | Type | Unit | Labels | Capability |
|---|---|---|---|---|
| `sol_svc_requests_total` | counter | `1` | `method`, `route`, `status_class` | `svc` |
| `sol_svc_request_duration_seconds` | histogram | seconds | `method`, `route` | `svc` |
| `sol_worker_messages_total` | counter | `1` | `status` | `worker` |
| `sol_worker_message_duration_seconds` | histogram | seconds | — | `worker` |
| `sol_worker_decode_errors_total` | counter | `1` | — | `worker` |
| `sol_worker_assigned_partitions` | gauge | `1` | — | `worker` (optional) |
| `sol_fn_invocations_total` | counter | `1` | `status` | `fn` |
| `sol_fn_duration_seconds` | histogram | seconds | — | `fn` |
| `sol_jobs_processed_total` | counter | `1` | `status`, `kind` | `jobs` (capability-specific) |
| `sol_jobs_job_duration_seconds` | histogram | seconds | `kind` | `jobs` (capability-specific) |
| `sol_jobs_handler_outcomes_total` | counter | `1` | `status`, `kind` | `jobs` (capability-specific) |
| `sol_jobs_queue_errors_total` | counter | `1` | `kind`, `action`, `reason` | `jobs` (capability-specific) |
| `sol_outbox_published_total` | counter | `1` | `kind`, `status` | `outbox` (capability-specific) |
| `sol_outbox_pending` | gauge | `1` | `kind` | `outbox` (capability-specific) |
| `sol_outbox_oldest_pending_seconds` | gauge | seconds | `kind` | `outbox` (capability-specific) |

Label values and precedence are part of the contract:

- `method` is `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, or `OTHER`; any other
  HTTP method normalizes to `OTHER`.
- `status_class` is the HTTP status's hundreds family: `2xx`, `3xx`, `4xx` or
  `5xx`.
- `route` is the matched route pattern (`/orders/:id`) or the fixed
  `unmatched` value; it is never the raw request path.
- `status` on `sol_worker_messages_total` is exactly `ok`, `fail` or
  `ack_failed`; decode failures use `sol_worker_decode_errors_total` instead.
- `status` on `sol_fn_invocations_total` is `ok`, `error` or `cancelled`.
- `sol_jobs_processed_total.status` is `ok`, `retry` or `failed`;
  `sol_jobs_handler_outcomes_total.status` is `ok` or `error`;
  `sol_jobs_queue_errors_total.action` is `renew`, `complete`, `retry` or
  `fail`, and its `reason` is `database_error` or `lease_lost`.
- `sol_outbox_published_total.status` is `ok`, `failed` or `mark_failed`.

Label ordering, metric-family ordering, help text and Prometheus exposition
formatting are not normative. The names, types, units, label names, label
values and precedence above are. The machine-readable definition is the
`metrics.vocabulary` conformance fixture; runtime definition and emission
evidence are recorded separately.

## Platform responsibilities

The platform may install Grafana, Loki, Prometheus, Tempo, alerting rules, and
collectors as declared deployment dependencies. Their APIs and interfaces remain
authoritative for query, visualization, and incident response. Sol verifies the
postconditions of operations it initiates; removing an observation wrapper does
not remove deployment readiness checks, rollout diagnostics, alert declaration
validation, or destructive absence verification.

The supported backend configuration is documented in
[Observability backends](../deployment/observability-backends.md). Alert
ownership and first-response procedures are in
[Production alert runbooks](../deployment/alert-runbooks.md).
