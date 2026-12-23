//! Rust runtime adapter for the Sol language-neutral conformance fixtures.
//!
//! The adapter is intentionally a single small executable. It translates the
//! fixture data into Rust's own framework calls, and spawns child copies of
//! itself for the process-level service/function lifecycle fixtures. It writes
//! the raw adapter result for the Python harness to validate and enrich.

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use sol_svc::axum::http::StatusCode;
use sol_svc::axum::routing::get;
use sol_svc::axum::Router;

const ADAPTER_ID: &str = "rust-conformance";
const ADAPTER_VERSION: &str = "1";
const TAXONOMY: [&str; 6] = [
    "SOL_WORKSPACE",
    "SOL_ENV",
    "SOL_DOMAIN",
    "SOL_SERVICE",
    "SOL_PRIMITIVE",
    "SOL_RELEASE",
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--probe-svc") {
        std::process::exit(probe_svc());
    }
    if args.get(1).map(String::as_str) == Some("--probe-fn") {
        std::process::exit(probe_fn());
    }
    std::process::exit(run_adapter());
}

fn probe_svc() -> i32 {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return 1;
    };
    runtime.block_on(async {
        let obs = sol_obs::Obs::from_env("conformance-svc");
        let routes = Router::new()
            .route("/charges", get(|| async { "ok" }))
            .route(
                "/conformance/redirect",
                get(|| async { (StatusCode::NOT_MODIFIED, "") }),
            )
            .route(
                "/conformance/error",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "conformance error") }),
            );
        match sol_svc::Service::new(obs)
            .routes(routes)
            .external("/charges")
            .external("/does-not-exist")
            .external("/conformance/redirect")
            .external("/conformance/error")
            .run()
            .await
        {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("conformance svc probe: {error}");
                1
            }
        }
    })
}

fn probe_fn() -> i32 {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return 1;
    };
    runtime.block_on(async {
        let outcome = std::env::var("SOL_CONFORMANCE_FN_OUTCOME").unwrap_or_default();
        let obs = sol_obs::Obs::from_env("conformance-fn");
        let observed = obs.clone();
        let function = sol_fn::Function::new(obs);
        let operation = async move {
            match outcome.as_str() {
                "ok" => Ok(()),
                "error" => Err("conformance function failure".to_string()),
                "wait" => {
                    std::future::pending::<()>().await;
                    Ok(())
                }
                _ => Err(format!("unknown function outcome {outcome:?}")),
            }
        };
        let result = function.run(operation).await;
        if let Ok(path) = std::env::var("SOL_CONFORMANCE_METRICS_FILE") {
            let (body, _) = observed.render_metrics();
            let _ = std::fs::write(path, body);
        }
        match result {
            Ok(()) => 0,
            Err(sol_fn::FunctionError::Signalled) => 130,
            Err(sol_fn::FunctionError::Failed(message)) => {
                eprintln!("conformance fn probe: {message}");
                1
            }
        }
    })
}

fn run_adapter() -> i32 {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        eprintln!("conformance rust adapter: could not start runtime");
        return 2;
    };
    runtime.block_on(async {
        match adapter().await {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("conformance rust adapter: {error}");
                2
            }
        }
    })
}

struct Fixture {
    fixture_id: String,
    layer: String,
    owner: String,
    data: Value,
}

fn fixture_dir() -> PathBuf {
    std::env::var_os("SOL_CONFORMANCE_FIXTURES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("internal/specs/conformance/fixtures"))
}

fn load_fixtures(dir: &Path) -> Result<Vec<Fixture>, String> {
    let mut paths = std::fs::read_dir(dir)
        .map_err(|error| format!("could not read {}: {error}", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut fixtures = Vec::new();
    for path in paths {
        let document: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?,
        )
        .map_err(|error| format!("{} is not JSON: {error}", path.display()))?;
        let list = document
            .get("fixtures")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{} has no fixtures array", path.display()))?;
        for fixture in list {
            let fixture_id = fixture
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{} has a fixture without id", path.display()))?;
            let layer = fixture
                .get("layer")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{} fixture {fixture_id} has no layer", path.display()))?;
            let owner = fixture
                .get("owner")
                .and_then(Value::as_str)
                .unwrap_or("runtime");
            let data = fixture
                .get("data")
                .cloned()
                .ok_or_else(|| format!("{} fixture {fixture_id} has no data", path.display()))?;
            fixtures.push(Fixture {
                fixture_id: fixture_id.to_string(),
                layer: layer.to_string(),
                owner: owner.to_string(),
                data,
            });
        }
    }
    Ok(fixtures)
}

fn git_revision() -> String {
    let root = std::env::var("SOL_CONFORMANCE_REPO_ROOT").unwrap_or_else(|_| ".".to_string());
    let output = Command::new("git")
        .args(["-C", &root, "rev-parse", "HEAD"])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => "unknown".to_string(),
    }
}

async fn adapter() -> Result<(), String> {
    let layer = std::env::var("SOL_CONFORMANCE_LAYER").unwrap_or_else(|_| "core".to_string());
    let out = std::env::var("SOL_CONFORMANCE_OUT")
        .map_err(|_| "SOL_CONFORMANCE_OUT is not set".to_string())?;
    let fixtures = load_fixtures(&fixture_dir())?;
    let vocabulary = fixtures
        .iter()
        .find(|fixture| fixture.fixture_id == "metrics.vocabulary")
        .map(|fixture| fixture.data.clone())
        .ok_or_else(|| "metrics.vocabulary fixture is missing".to_string())?;
    let mut results = Vec::new();
    for fixture in fixtures {
        if fixture.layer != layer {
            continue;
        }
        let outcome = if fixture.owner != "runtime" {
            Outcome::not_applicable("the fixture is owned by Sol; see the Sol conformance result")
        } else if fixture.layer != "core" {
            Outcome::not_implemented("the Rust adapter currently implements the core layer only")
        } else {
            check_fixture(&fixture, &vocabulary).await
        };
        let mut result = Map::new();
        result.insert("fixture_id".to_string(), json!(fixture.fixture_id));
        result.insert("status".to_string(), json!(outcome.status));
        if let Some(detail) = outcome.detail {
            result.insert("detail".to_string(), json!(detail));
        }
        if let Some(evidence) = outcome.evidence {
            result.insert("evidence".to_string(), json!(evidence));
        }
        results.push(Value::Object(result));
    }
    let raw = json!({
        "runtime": {
            "language": "rust",
            "implementation": "framework/rust (sol-obs, sol-svc, sol-kafka, sol-worker, sol-fn)",
            "version": env!("CARGO_PKG_VERSION"),
            "revision": git_revision()
        },
        "adapter": {
            "id": ADAPTER_ID,
            "version": ADAPTER_VERSION
        },
        "results": results
    });
    std::fs::write(&out, serde_json::to_string_pretty(&raw).unwrap())
        .map_err(|error| format!("could not write result {out}: {error}"))
}

struct Outcome {
    status: &'static str,
    detail: Option<String>,
    evidence: Option<String>,
}

impl Outcome {
    fn pass(detail: impl Into<String>) -> Self {
        Self {
            status: "pass",
            detail: Some(detail.into()),
            evidence: None,
        }
    }

    fn fail(error: impl Into<String>) -> Self {
        Self {
            status: "fail",
            detail: Some(error.into()),
            evidence: None,
        }
    }

    fn not_implemented(detail: impl Into<String>) -> Self {
        Self {
            status: "not_implemented",
            detail: Some(detail.into()),
            evidence: None,
        }
    }

    fn not_applicable(detail: impl Into<String>) -> Self {
        Self {
            status: "not_applicable",
            detail: Some(detail.into()),
            evidence: None,
        }
    }
}

async fn check_fixture(fixture: &Fixture, vocabulary: &Value) -> Outcome {
    let checked = match fixture.fixture_id.as_str() {
        "svc.built_in_endpoints" => svc_built_in_endpoints().await,
        "svc.sigterm_readiness_and_shutdown" => svc_sigterm_readiness_and_shutdown().await,
        "fn.exit_codes" => fn_exit_codes().await,
        "kafka.wire_format.round_trip" => kafka_wire_round_trip(&fixture.data),
        "kafka.wire_format.invalid_frames" => kafka_wire_invalid_frames(&fixture.data),
        "kafka.dlq.canonical_group" => kafka_dlq_canonical_group(&fixture.data),
        "kafka.dlq.decode_failure_headers" => kafka_dlq_headers(&fixture.data),
        "identity.projected_labels" => identity_projected_labels(&fixture.data),
        "identity.service_precedence" => identity_service_precedence(&fixture.data),
        "identity.env_absent" => identity_env_absent(&fixture.data),
        "metrics.route_label" => metrics_route_label(&fixture.data),
        "metrics.definitions" => metrics_definitions(&fixture.data, vocabulary),
        "metrics.emission.svc" => metrics_emission_svc(&fixture.data, vocabulary).await,
        "metrics.emission.worker" => Err(
            "Rust worker metric emission requires the broker-backed worker lifecycle; \
             definition evidence is reported separately"
                .to_string(),
        ),
        "metrics.emission.fn" => metrics_emission_fn(&fixture.data, vocabulary).await,
        "trace.traceparent" => trace_traceparent(&fixture.data),
        "trace.injection_replaces_existing" => trace_injection(&fixture.data),
        "contract.projection.v1" | "contract.subject_and_registration" => {
            Err("Sol-owned contract reconciliation (W2); not a Rust runtime capability".to_string())
        }
        _ => Err(format!(
            "no Rust adapter for fixture {}",
            fixture.fixture_id
        )),
    };
    match checked {
        Ok(detail) => Outcome::pass(detail),
        Err(error) => {
            if matches!(
                fixture.fixture_id.as_str(),
                "contract.projection.v1"
                    | "contract.subject_and_registration"
                    | "metrics.emission.worker"
            ) {
                Outcome::not_implemented(error)
            } else {
                Outcome::fail(error)
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(value: &str) -> Result<Vec<u8>, String> {
    if value.len() & 1 != 0 {
        return Err("odd hex length".to_string());
    }
    (0..value.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&value[index..index + 2], 16)
                .map_err(|_| format!("invalid hex in {value:?}"))
        })
        .collect()
}

fn header_pairs(value: &Value) -> Result<Vec<(String, String)>, String> {
    value
        .as_array()
        .ok_or_else(|| "headers must be an array".to_string())?
        .iter()
        .map(|pair| {
            let pair = pair
                .as_array()
                .ok_or_else(|| "a header must be an array".to_string())?;
            let name = pair
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| "a header has no name".to_string())?;
            let value = pair
                .get(1)
                .and_then(Value::as_str)
                .ok_or_else(|| "a header has no value".to_string())?;
            Ok((name.to_string(), value.to_string()))
        })
        .collect()
}

fn header_map(value: &Value) -> Result<BTreeMap<String, String>, String> {
    scalar_map(value)
}

fn kafka_wire_round_trip(data: &Value) -> Result<String, String> {
    let cases = data
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "cases must be an array".to_string())?;
    for case in cases {
        let schema_id = case
            .get("schema_id")
            .and_then(Value::as_u64)
            .ok_or_else(|| "case has no schema_id".to_string())? as u32;
        let payload = case
            .get("json")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no json".to_string())?;
        let expected = case
            .get("frame_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no frame_hex".to_string())?;
        let frame = sol_kafka::encode_wire(schema_id, payload.as_bytes());
        if hex(&frame) != expected {
            return Err(format!("schema {schema_id}: encoded frame differs"));
        }
        let (decoded_id, decoded) = sol_kafka::decode_wire(&frame)
            .map_err(|error| format!("schema {schema_id}: decode failed: {error}"))?;
        if decoded_id != schema_id || decoded != payload.as_bytes() {
            return Err(format!("schema {schema_id}: round trip differs"));
        }
    }
    Ok("all wire fixtures round-trip".to_string())
}

fn kafka_wire_invalid_frames(data: &Value) -> Result<String, String> {
    let cases = data
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "cases must be an array".to_string())?;
    for case in cases {
        let bytes = hex_decode(
            case.get("bytes_hex")
                .and_then(Value::as_str)
                .ok_or_else(|| "case has no bytes_hex".to_string())?,
        )?;
        let expected = case
            .get("error_contains")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no error_contains".to_string())?;
        match sol_kafka::decode_wire(&bytes) {
            Ok(_) => return Err(format!("frame {case:?} was accepted")),
            Err(error) => {
                if !error
                    .to_string()
                    .to_lowercase()
                    .contains(&expected.to_lowercase())
                {
                    return Err(format!(
                        "frame error {error:?} does not contain {expected:?}"
                    ));
                }
            }
        }
    }
    Ok("invalid frames are rejected".to_string())
}

fn kafka_dlq_canonical_group(data: &Value) -> Result<String, String> {
    let cases = data
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "cases must be an array".to_string())?;
    for case in cases {
        let source = case
            .get("source")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no source".to_string())?;
        let group = case
            .get("group_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no group_id".to_string())?;
        let expected = case
            .get("dlq_topic")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no dlq_topic".to_string())?;
        let actual = sol_kafka::dlq_topic_name(source, group);
        if actual != expected {
            return Err(format!(
                "DLQ for {source}/{group} was {actual:?}, expected {expected:?}"
            ));
        }
    }
    Ok("canonical DLQ names match".to_string())
}

fn kafka_dlq_headers(data: &Value) -> Result<String, String> {
    let given = data
        .get("given")
        .ok_or_else(|| "fixture has no given".to_string())?;
    let original = header_map(
        given
            .get("original_headers")
            .ok_or_else(|| "given has no original_headers".to_string())?,
    )?;
    let decode_error = given
        .get("decode_error")
        .and_then(Value::as_str)
        .ok_or_else(|| "given has no decode_error".to_string())?;
    let group_id = given
        .get("group_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "given has no group_id".to_string())?;
    let expected = header_map(
        data.get("expect")
            .and_then(|expect| expect.get("header_values"))
            .ok_or_else(|| "expect has no header_values".to_string())?,
    )?;
    let original = original.into_iter().collect::<Vec<_>>();
    let actual = sol_kafka::decode_failure_headers(&original, decode_error, group_id);
    for (name, value) in expected {
        match actual.iter().find(|(header, _)| header == &name) {
            Some((_, header_value)) if header_value == &value => {}
            Some((_, header_value)) => {
                return Err(format!(
                    "DLQ header {name:?} was {header_value:?}, expected {value:?}"
                ));
            }
            None => return Err(format!("DLQ header {name:?} is missing")),
        }
    }
    Ok("DLQ headers match".to_string())
}

fn scalar_map(value: &Value) -> Result<BTreeMap<String, String>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "expected a JSON object".to_string())?;
    object
        .iter()
        .map(|(key, value)| {
            value
                .as_str()
                .map(|value| (key.clone(), value.to_string()))
                .ok_or_else(|| format!("{key} is not a string"))
        })
        .collect()
}

fn with_taxonomy_env<T>(env: &BTreeMap<String, String>, f: impl FnOnce() -> T) -> T {
    let saved: Vec<(&str, Option<String>)> = TAXONOMY
        .iter()
        .map(|name| (*name, std::env::var(name).ok()))
        .collect();
    for name in TAXONOMY {
        std::env::remove_var(name);
    }
    for (name, value) in env {
        std::env::set_var(name, value);
    }
    let result = f();
    for (name, value) in saved {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
    result
}

fn actual_labels() -> BTreeMap<String, String> {
    sol_obs::WorkloadIdentity::from_env()
        .fields
        .into_iter()
        .collect()
}

fn identity_projected_labels(data: &Value) -> Result<String, String> {
    let given_env = scalar_map(
        data.get("given")
            .and_then(|given| given.get("env"))
            .ok_or_else(|| "given has no env".to_string())?,
    )?;
    let expected = scalar_map(
        data.get("expect")
            .and_then(|expect| expect.get("labels"))
            .ok_or_else(|| "expect has no labels".to_string())?,
    )?;
    let actual = with_taxonomy_env(&given_env, actual_labels);
    if actual != expected {
        return Err(format!(
            "identity labels differ: {actual:?} != {expected:?}"
        ));
    }
    Ok("all six identity labels are present".to_string())
}

fn identity_service_precedence(data: &Value) -> Result<String, String> {
    let given = data
        .get("given")
        .ok_or_else(|| "fixture has no given".to_string())?;
    let env = scalar_map(
        given
            .get("env")
            .ok_or_else(|| "given has no env".to_string())?,
    )?;
    let fallback = given
        .get("fallback_service")
        .and_then(Value::as_str)
        .ok_or_else(|| "given has no fallback_service".to_string())?;
    let expected = data
        .get("expect")
        .and_then(|expect| expect.get("service"))
        .and_then(Value::as_str)
        .ok_or_else(|| "expect has no service".to_string())?;
    let actual = with_taxonomy_env(&env, || {
        sol_obs::WorkloadIdentity::from_env().service(fallback)
    });
    if actual != expected {
        return Err(format!("service was {actual:?}, expected {expected:?}"));
    }
    Ok("SOL_SERVICE wins over the fallback".to_string())
}

fn identity_env_absent(data: &Value) -> Result<String, String> {
    let given_env = scalar_map(
        data.get("given")
            .and_then(|given| given.get("env"))
            .ok_or_else(|| "given has no env".to_string())?,
    )?;
    let expected = scalar_map(
        data.get("expect")
            .and_then(|expect| expect.get("labels"))
            .ok_or_else(|| "expect has no labels".to_string())?,
    )?;
    let actual = with_taxonomy_env(&given_env, actual_labels);
    if actual != expected || actual.contains_key("env") {
        return Err(format!(
            "identity without SOL_ENV differs: {actual:?} != {expected:?}"
        ));
    }
    Ok("SOL_ENV is absent when no target resolves".to_string())
}

fn metrics_route_label(data: &Value) -> Result<String, String> {
    let cases = data
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "cases must be an array".to_string())?;
    for case in cases {
        let route = case
            .get("route")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no route".to_string())?;
        let expected = case
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| "case has no label".to_string())?;
        let actual = sol_obs::route_label(route);
        if actual != expected {
            return Err(format!("route label for {route:?} was {actual:?}"));
        }
    }
    Ok("route labels match".to_string())
}

fn string_list(value: &Value) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| "expected an array".to_string())?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| "array item was not a string".to_string())
        })
        .collect()
}

fn sorted_strings(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

fn required_metrics<'a>(
    vocabulary: &'a Value,
    capability: &str,
    requirement: &str,
) -> Result<Vec<&'a Value>, String> {
    let metrics = vocabulary
        .get("metrics")
        .and_then(Value::as_array)
        .ok_or_else(|| "metrics.vocabulary has no metrics array".to_string())?;
    let mut required = Vec::new();
    for metric in metrics {
        if metric.get("capability").and_then(Value::as_str) == Some(capability)
            && metric.get("requirement").and_then(Value::as_str) == Some(requirement)
        {
            required.push(metric);
        }
    }
    Ok(required)
}

fn metric_label_values(metric: &Value) -> Result<BTreeMap<String, Vec<String>>, String> {
    let Some(values) = metric.get("label_values") else {
        return Ok(BTreeMap::new());
    };
    let fields = values
        .as_object()
        .ok_or_else(|| "label_values must be an object".to_string())?;
    let mut result = BTreeMap::new();
    for (label, values) in fields {
        result.insert(label.clone(), string_list(values)?);
    }
    Ok(result)
}

fn check_vocabulary_reference(data: &Value) -> Result<(), String> {
    match data.get("vocabulary_fixture").and_then(Value::as_str) {
        Some("metrics.vocabulary") => Ok(()),
        Some(other) => Err(format!(
            "fixture references vocabulary {other:?}, expected metrics.vocabulary"
        )),
        None => Err("fixture has no vocabulary_fixture".to_string()),
    }
}

#[derive(Debug)]
struct MetricSample {
    name: String,
    labels: BTreeMap<String, String>,
}

#[derive(Debug)]
struct ParsedMetrics {
    types: BTreeMap<String, String>,
    samples: Vec<MetricSample>,
}

fn parse_labels(text: &str) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((key, value)) = part.split_once('=') {
            labels.insert(
                key.trim().to_string(),
                value.trim().trim_matches('"').to_string(),
            );
        }
    }
    labels
}

fn parse_type_line(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("# TYPE ")?;
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() == 2 {
        Some((parts[0].to_string(), parts[1].to_string()))
    } else {
        None
    }
}

fn parse_sample_line(line: &str) -> Option<MetricSample> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let name_end = line.find(|character: char| character == '{' || character == ' ')?;
    let name = line[..name_end].to_string();
    let labels = if line[name_end..].starts_with('{') {
        let rest = &line[name_end + 1..];
        let close = rest.find('}')?;
        parse_labels(&rest[..close])
    } else {
        BTreeMap::new()
    };
    Some(MetricSample { name, labels })
}

fn parse_metrics(text: &str) -> ParsedMetrics {
    let mut types = BTreeMap::new();
    let mut samples = Vec::new();
    for line in text.lines() {
        if let Some((name, kind)) = parse_type_line(line) {
            types.insert(name, kind);
        } else if let Some(sample) = parse_sample_line(line) {
            samples.push(sample);
        }
    }
    ParsedMetrics { types, samples }
}

fn check_emitted_metrics(
    parsed: &ParsedMetrics,
    metrics: &[&Value],
    route_fallback: Option<&str>,
    matched_route: Option<&str>,
    unmatched_routes: &[&str],
) -> Result<String, String> {
    for metric in metrics {
        let name = metric
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "metric has no name".to_string())?;
        let kind = metric
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("metric {name} has no type"))?;
        match parsed.types.get(name).map(String::as_str) {
            Some(declared) if declared == kind => {}
            Some(declared) => {
                return Err(format!(
                    "metric {name} type was {declared:?}, expected {kind:?}"
                ))
            }
            None => return Err(format!("metric {name} type was missing, expected {kind:?}")),
        }
        let expected_labels = metric
            .get("labels")
            .ok_or_else(|| format!("metric {name} has no labels"))?;
        let expected_labels = sorted_strings(string_list(expected_labels)?);
        let sample_name = if kind == "histogram" {
            format!("{name}_count")
        } else {
            name.to_string()
        };
        let samples: Vec<&MetricSample> = parsed
            .samples
            .iter()
            .filter(|sample| sample.name == sample_name)
            .collect();
        if samples.is_empty() {
            return Err(format!("metric {name} was not emitted"));
        }
        for sample in &samples {
            let actual: Vec<String> = sample.labels.keys().cloned().collect();
            if actual != expected_labels {
                return Err(format!(
                    "metric {name} labels were {actual:?}, expected {expected_labels:?}"
                ));
            }
        }
        for (label, allowed) in metric_label_values(metric)? {
            let mut observed = Vec::new();
            for sample in &samples {
                if let Some(value) = sample.labels.get(&label) {
                    observed.push(value.clone());
                }
            }
            if observed.is_empty() {
                return Err(format!("metric {name} did not emit label {label}"));
            }
            for value in &observed {
                if !allowed.contains(value) {
                    return Err(format!(
                        "metric {name} label {label} emitted disallowed value {value:?}"
                    ));
                }
            }
            let observed = sorted_strings(observed);
            let mut observed = observed;
            observed.dedup();
            let expected = sorted_strings(allowed);
            if observed != expected {
                return Err(format!(
                    "metric {name} label {label} values were {observed:?}, expected {expected:?}"
                ));
            }
        }
        if let (Some(fallback), Some(matched)) = (route_fallback, matched_route) {
            if expected_labels.iter().any(|label| label == "route") {
                let routes: Vec<&String> = samples
                    .iter()
                    .filter_map(|sample| sample.labels.get("route"))
                    .collect();
                if !routes.iter().any(|route| route.as_str() == fallback) {
                    return Err(format!(
                        "metric {name} did not emit route fallback {fallback:?}"
                    ));
                }
                if !routes.iter().any(|route| route.as_str() == matched) {
                    return Err(format!(
                        "metric {name} did not emit matched route {matched:?}"
                    ));
                }
                for route in routes {
                    if unmatched_routes.contains(&route.as_str()) {
                        return Err(format!(
                            "metric {name} used raw unmatched path {route:?} as its route label"
                        ));
                    }
                }
            }
        }
    }
    Ok(format!(
        "{} required metric families emitted with canonical labels",
        metrics.len()
    ))
}

fn rust_metric_constant(name: &str) -> Option<&'static str> {
    match name {
        "sol_svc_requests_total" => Some(sol_obs::SOL_SVC_REQUESTS_TOTAL),
        "sol_svc_request_duration_seconds" => Some(sol_obs::SOL_SVC_REQUEST_DURATION_SECONDS),
        "sol_worker_messages_total" => Some(sol_obs::SOL_WORKER_MESSAGES_TOTAL),
        "sol_worker_message_duration_seconds" => Some(sol_obs::SOL_WORKER_MESSAGE_DURATION_SECONDS),
        "sol_worker_decode_errors_total" => Some(sol_obs::SOL_WORKER_DECODE_ERRORS_TOTAL),
        _ => None,
    }
}

fn fixture_capabilities(data: &Value) -> Result<Vec<String>, String> {
    string_list(
        data.get("capabilities")
            .ok_or_else(|| "fixture has no capabilities".to_string())?,
    )
}

fn fixture_requirement(data: &Value) -> Result<&str, String> {
    data.get("metric_requirement")
        .and_then(Value::as_str)
        .ok_or_else(|| "fixture has no metric_requirement".to_string())
}

fn metrics_definitions(data: &Value, vocabulary: &Value) -> Result<String, String> {
    check_vocabulary_reference(data)?;
    let capabilities = fixture_capabilities(data)?;
    let requirement = fixture_requirement(data)?;
    let mut required = Vec::new();
    for capability in &capabilities {
        required.extend(required_metrics(vocabulary, capability, requirement)?);
    }
    for metric in &required {
        let name = metric
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "metric has no name".to_string())?;
        let constant = rust_metric_constant(name)
            .ok_or_else(|| format!("no Rust metric definition probe for {name}"))?;
        if constant != name {
            return Err(format!(
                "Rust metric definition {constant:?} does not match {name:?}"
            ));
        }
    }

    let helpers = vocabulary
        .get("label_helpers")
        .and_then(Value::as_object)
        .ok_or_else(|| "metrics.vocabulary has no label_helpers".to_string())?;
    let method = helpers
        .get("method")
        .and_then(Value::as_object)
        .ok_or_else(|| "label_helpers has no method".to_string())?;
    let method_values = string_list(
        method
            .get("values")
            .ok_or_else(|| "method helper has no values".to_string())?,
    )?;
    let method_constant: Vec<String> = sol_obs::SOL_SVC_HTTP_METHODS
        .iter()
        .map(|value| value.to_string())
        .collect();
    if sorted_strings(method_values.clone()) != sorted_strings(method_constant) {
        return Err(format!(
            "method label values were {method_values:?}, expected {:?}",
            sol_obs::SOL_SVC_HTTP_METHODS
        ));
    }
    for value in &method_values {
        if sol_obs::http_method_label(value) != value.as_str() {
            return Err(format!(
                "http_method_label({value:?}) returned {:?}",
                sol_obs::http_method_label(value)
            ));
        }
    }
    let fallback = method
        .get("fallback")
        .and_then(Value::as_str)
        .ok_or_else(|| "method helper has no fallback".to_string())?;
    if sol_obs::http_method_label("BREW") != fallback {
        return Err("http_method_label fallback does not match the vocabulary".to_string());
    }

    let route = helpers
        .get("route")
        .and_then(Value::as_object)
        .ok_or_else(|| "label_helpers has no route".to_string())?;
    let route_fallback = route
        .get("fallback")
        .and_then(Value::as_str)
        .ok_or_else(|| "route helper has no fallback".to_string())?;
    if sol_obs::UNMATCHED_ROUTE != route_fallback {
        return Err("UNMATCHED_ROUTE does not match the route fallback".to_string());
    }

    let status_class = helpers
        .get("status_class")
        .and_then(Value::as_object)
        .ok_or_else(|| "label_helpers has no status_class".to_string())?;
    let status_values = string_list(
        status_class
            .get("values")
            .ok_or_else(|| "status_class helper has no values".to_string())?,
    )?;
    let status_constant: Vec<String> = sol_obs::SOL_SVC_STATUS_CLASSES
        .iter()
        .map(|value| value.to_string())
        .collect();
    if sorted_strings(status_values.clone()) != sorted_strings(status_constant) {
        return Err(format!(
            "status_class label values were {status_values:?}, expected {:?}",
            sol_obs::SOL_SVC_STATUS_CLASSES
        ));
    }
    let produced: Vec<String> = [200u16, 302, 404, 503]
        .iter()
        .map(|status| sol_obs::status_class(*status))
        .collect();
    if sorted_strings(produced) != sorted_strings(status_values) {
        return Err("status_class helper did not produce the canonical label values".to_string());
    }

    let worker_metric = required
        .iter()
        .find(|metric| {
            metric.get("name").and_then(Value::as_str) == Some("sol_worker_messages_total")
        })
        .ok_or_else(|| "required worker metrics have no messages_total".to_string())?;
    let worker_status = metric_label_values(worker_metric)?
        .remove("status")
        .ok_or_else(|| "sol_worker_messages_total has no status label values".to_string())?;
    let worker_constant: Vec<String> = sol_obs::SOL_WORKER_MESSAGE_STATUSES
        .iter()
        .map(|value| value.to_string())
        .collect();
    if sorted_strings(worker_status) != sorted_strings(worker_constant) {
        return Err("worker message status values differ from the Rust vocabulary".to_string());
    }

    Ok(
        "required service/worker metric name constants, method/route/status-class \
        helpers and worker status values match the canonical vocabulary; this is \
        definition evidence, not metric-family emission"
            .to_string(),
    )
}

async fn request_status(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
) -> Result<u16, String> {
    let response = client
        .request(method, url)
        .send()
        .await
        .map_err(|error| format!("request to {url} failed: {error}"))?;
    Ok(response.status().as_u16())
}

async fn metrics_emission_svc(data: &Value, vocabulary: &Value) -> Result<String, String> {
    check_vocabulary_reference(data)?;
    let requirement = fixture_requirement(data)?;
    let required = required_metrics(vocabulary, "svc", requirement)?;
    let route_fallback = vocabulary
        .get("label_helpers")
        .and_then(|helpers| helpers.get("route"))
        .and_then(|route| route.get("fallback"))
        .and_then(Value::as_str)
        .ok_or_else(|| "metrics.vocabulary has no route fallback".to_string())?;
    let port = free_port()?;
    let mut command = probe_command("--probe-svc")?;
    command.env("PORT", port.to_string());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not spawn svc probe: {error}"))?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("could not build HTTP client: {error}"))?;
    let base = format!("http://127.0.0.1:{port}");
    let result = async {
        wait_for_ready(&client, &base, Duration::from_secs(10)).await?;
        if request_status(&client, reqwest::Method::GET, &format!("{base}/charges")).await? != 200 {
            return Err("GET /charges did not return 200".to_string());
        }
        for method in [
            reqwest::Method::POST,
            reqwest::Method::PUT,
            reqwest::Method::PATCH,
            reqwest::Method::DELETE,
        ] {
            let status = request_status(&client, method, &format!("{base}/charges")).await?;
            if status != 405 {
                return Err(format!(
                    "disallowed method on /charges returned {status}, expected 405"
                ));
            }
        }
        let brew = reqwest::Method::from_bytes(b"BREW")
            .map_err(|error| format!("could not build BREW method: {error}"))?;
        let brew_status = request_status(&client, brew, &format!("{base}/charges")).await?;
        if brew_status != 405 {
            return Err(format!(
                "BREW /charges returned {brew_status}, expected 405"
            ));
        }
        if request_status(
            &client,
            reqwest::Method::GET,
            &format!("{base}/does-not-exist"),
        )
        .await?
            != 404
        {
            return Err("GET /does-not-exist did not return 404".to_string());
        }
        if request_status(
            &client,
            reqwest::Method::GET,
            &format!("{base}/conformance/redirect"),
        )
        .await?
            != 304
        {
            return Err("GET /conformance/redirect did not return 304".to_string());
        }
        if request_status(
            &client,
            reqwest::Method::GET,
            &format!("{base}/conformance/error"),
        )
        .await?
            != 500
        {
            return Err("GET /conformance/error did not return 500".to_string());
        }
        let response = client
            .get(format!("{base}/metrics"))
            .send()
            .await
            .map_err(|error| format!("/metrics request failed: {error}"))?;
        if response.status().as_u16() != 200 {
            return Err(format!(
                "/metrics returned {}, expected 200",
                response.status().as_u16()
            ));
        }
        let metrics = response
            .text()
            .await
            .map_err(|error| format!("could not read /metrics: {error}"))?;
        let parsed = parse_metrics(&metrics);
        let detail = check_emitted_metrics(
            &parsed,
            &required,
            Some(route_fallback),
            Some("/charges"),
            &["/does-not-exist"],
        )?;
        Ok(format!(
            "service metric emission matches the canonical vocabulary; {detail}"
        ))
    }
    .await;
    let _ = signal_term(&child);
    let _ = wait_for_exit(&mut child, Duration::from_secs(10)).await;
    cleanup(&mut child);
    result
}

async fn metrics_emission_fn(data: &Value, vocabulary: &Value) -> Result<String, String> {
    check_vocabulary_reference(data)?;
    let requirement = fixture_requirement(data)?;
    let required = required_metrics(vocabulary, "fn", requirement)?;
    let (ok_code, ok_metrics) = run_fn_probe_collect("ok", None).await?;
    if ok_code != 0 {
        return Err(format!("successful fn exited {ok_code}, expected 0"));
    }
    let (error_code, error_metrics) = run_fn_probe_collect("error", None).await?;
    if error_code == 0 {
        return Err("failed fn exited 0".to_string());
    }
    let (signal_code, signal_metrics) =
        run_fn_probe_collect("wait", Some(Duration::from_millis(500))).await?;
    if signal_code != 130 {
        return Err(format!("signalled fn exited {signal_code}, expected 130"));
    }
    let metrics = format!("{ok_metrics}\n{error_metrics}\n{signal_metrics}");
    let parsed = parse_metrics(&metrics);
    let detail = check_emitted_metrics(&parsed, &required, None, None, &[])?;
    Ok(format!(
        "function metric families emitted across ok, error and signalled runs; {detail}"
    ))
}

fn trace_traceparent(data: &Value) -> Result<String, String> {
    let valid = data
        .get("valid")
        .and_then(Value::as_array)
        .ok_or_else(|| "valid must be an array".to_string())?;
    for case in valid {
        let value = case
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "valid case has no value".to_string())?;
        let context = sol_obs::TraceContext::parse(value)
            .ok_or_else(|| format!("{value:?} was not parsed"))?;
        let trace_id = case
            .get("trace_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let span_id = case
            .get("span_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let flags = case
            .get("flags")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if context.trace_id_hex() != trace_id
            || context.span_id_hex() != span_id
            || format!("{:02x}", context.trace_flags) != flags
        {
            return Err(format!("traceparent {value:?} parsed to different fields"));
        }
    }
    let invalid = data
        .get("invalid")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalid must be an array".to_string())?;
    for case in invalid {
        let value = case
            .as_str()
            .ok_or_else(|| "invalid entry is not a string".to_string())?;
        if sol_obs::TraceContext::parse(value).is_some() {
            return Err(format!("invalid traceparent {value:?} was accepted"));
        }
    }
    Ok("traceparent parse matches".to_string())
}

fn trace_injection(data: &Value) -> Result<String, String> {
    let given = data
        .get("given")
        .ok_or_else(|| "fixture has no given".to_string())?;
    let mut headers = header_pairs(
        given
            .get("headers")
            .ok_or_else(|| "given has no headers".to_string())?,
    )?;
    let traceparent = given
        .get("traceparent")
        .and_then(Value::as_str)
        .ok_or_else(|| "given has no traceparent".to_string())?;
    let context = sol_obs::TraceContext::parse(traceparent)
        .ok_or_else(|| "fixture traceparent is not valid".to_string())?;
    sol_obs::inject_traceparent(&mut headers, &context);
    let count = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("traceparent"))
        .count();
    let other = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("x-other"))
        .map(|(_, value)| value.as_str());
    if count != 1 || other != Some("keep") {
        return Err(format!("injected headers were {headers:?}"));
    }
    Ok("traceparent is injected exactly once".to_string())
}

fn free_port() -> Result<u16, String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|error| format!("free port: {error}"))?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| format!("free port: {error}"))
}

fn probe_command(mode: &str) -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|error| format!("current exe: {error}"))?;
    let mut command = Command::new(exe);
    command.arg(mode);
    for name in ["LOKI_URL", "TEMPO_URL", "PUSHGATEWAY_URL"] {
        command.env_remove(name);
    }
    Ok(command)
}

async fn wait_for_status(
    client: &reqwest::Client,
    url: &str,
    timeout: Duration,
) -> Result<u16, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(response) = client.get(url).send().await {
            return Ok(response.status().as_u16());
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting for {url}"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_for_ready(
    client: &reqwest::Client,
    base: &str,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(response) = client.get(format!("{base}/healthz")).send().await {
            if response.status().as_u16() == 200 {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for /healthz".to_string());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_for_exit(
    child: &mut Child,
    timeout: Duration,
) -> Result<Option<std::process::ExitStatus>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("waiting for child: {error}"))?
        {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn signal_term(child: &Child) -> Result<(), String> {
    let result = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    if result == 0 {
        Ok(())
    } else {
        Err("could not send SIGTERM".to_string())
    }
}

fn cleanup(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

async fn svc_built_in_endpoints() -> Result<String, String> {
    let port = free_port()?;
    let mut command = probe_command("--probe-svc")?;
    command.env("PORT", port.to_string());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not spawn svc probe: {error}"))?;
    let client = reqwest::Client::new();
    let base = format!("http://127.0.0.1:{port}");
    let result = async {
        wait_for_ready(&client, &base, Duration::from_secs(10)).await?;
        for (path, expected) in [("/healthz", 200), ("/readyz", 200)] {
            let status =
                wait_for_status(&client, &format!("{base}{path}"), Duration::from_secs(2)).await?;
            if status != expected {
                return Err(format!("{path} returned {status}, expected {expected}"));
            }
        }
        let response = client
            .get(format!("{base}/metrics"))
            .send()
            .await
            .map_err(|error| format!("/metrics request failed: {error}"))?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if status != 200 || !content_type.starts_with("text/plain; version=0.0.4") {
            return Err(format!(
                "/metrics returned {status} with content-type {content_type:?}"
            ));
        }
        Ok("built-in endpoints are healthy".to_string())
    }
    .await;
    let _ = signal_term(&child);
    let _ = wait_for_exit(&mut child, Duration::from_secs(10)).await;
    cleanup(&mut child);
    result
}

async fn svc_sigterm_readiness_and_shutdown() -> Result<String, String> {
    let port = free_port()?;
    let mut command = probe_command("--probe-svc")?;
    command.env("PORT", port.to_string());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not spawn svc probe: {error}"))?;
    let client = reqwest::Client::new();
    let base = format!("http://127.0.0.1:{port}");
    let result = async {
        wait_for_ready(&client, &base, Duration::from_secs(10)).await?;
        signal_term(&child)?;
        let status = wait_for_status(
            &client,
            &format!("{base}/readyz"),
            Duration::from_millis(900),
        )
        .await?;
        if status != 503 {
            return Err(format!(
                "/readyz after SIGTERM returned {status}, expected 503"
            ));
        }
        let exit = wait_for_exit(&mut child, Duration::from_secs(40)).await?;
        match exit {
            Some(status) if status.code() == Some(0) => {
                Ok("SIGTERM turns readiness to 503 and the process exits 0".to_string())
            }
            Some(status) => Err(format!(
                "svc probe exited with {:?}, expected 0",
                status.code()
            )),
            None => Err("svc probe did not exit within the shutdown budget".to_string()),
        }
    }
    .await;
    if result.is_err() {
        cleanup(&mut child);
    }
    result
}

async fn run_fn_probe_collect(
    outcome: &str,
    signal_after: Option<Duration>,
) -> Result<(i32, String), String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let metrics_path = std::env::temp_dir().join(format!(
        "sol-conformance-fn-{}-{stamp}-{outcome}.metrics",
        std::process::id()
    ));
    let mut command = probe_command("--probe-fn")?;
    command.env("SOL_CONFORMANCE_FN_OUTCOME", outcome);
    command.env("SOL_CONFORMANCE_METRICS_FILE", &metrics_path);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not spawn fn probe: {error}"))?;
    if let Some(delay) = signal_after {
        tokio::time::sleep(delay).await;
        signal_term(&child)?;
    }
    let exit = wait_for_exit(&mut child, Duration::from_secs(10)).await?;
    let code = match exit {
        Some(status) => status.code().unwrap_or(-1),
        None => {
            cleanup(&mut child);
            return Err("fn probe did not exit".to_string());
        }
    };
    let metrics = std::fs::read_to_string(&metrics_path).unwrap_or_default();
    let _ = std::fs::remove_file(&metrics_path);
    Ok((code, metrics))
}

async fn run_fn_probe(outcome: &str, signal_after: Option<Duration>) -> Result<i32, String> {
    Ok(run_fn_probe_collect(outcome, signal_after).await?.0)
}

async fn fn_exit_codes() -> Result<String, String> {
    let ok = run_fn_probe("ok", None).await?;
    if ok != 0 {
        return Err(format!("successful fn exited {ok}, expected 0"));
    }
    let error = run_fn_probe("error", None).await?;
    if error == 0 {
        return Err("failed fn exited 0".to_string());
    }
    let signalled = run_fn_probe("wait", Some(Duration::from_millis(500))).await?;
    if signalled != 130 {
        return Err(format!("signalled fn exited {signalled}, expected 130"));
    }
    Ok("fn exit codes 0, non-zero and 130 match".to_string())
}
