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
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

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
        match sol_svc::Service::new(obs).run().await {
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
        match function.run(operation).await {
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
            let owner = fixture.get("owner").and_then(Value::as_str).unwrap_or("runtime");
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
            check_fixture(&fixture).await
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

async fn check_fixture(fixture: &Fixture) -> Outcome {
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
        "trace.traceparent" => trace_traceparent(&fixture.data),
        "trace.injection_replaces_existing" => trace_injection(&fixture.data),
        "contract.projection.v1" | "contract.subject_and_registration" => {
            Err("Sol-owned contract reconciliation (W2); not a Rust runtime capability".to_string())
        }
        "metrics.vocabulary" => {
            Err("primitive metric probes are not implemented in this W1 adapter yet".to_string())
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
                    | "metrics.vocabulary"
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

async fn run_fn_probe(outcome: &str, signal_after: Option<Duration>) -> Result<i32, String> {
    let mut command = probe_command("--probe-fn")?;
    command.env("SOL_CONFORMANCE_FN_OUTCOME", outcome);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not spawn fn probe: {error}"))?;
    if let Some(delay) = signal_after {
        tokio::time::sleep(delay).await;
        signal_term(&child)?;
    }
    let exit = wait_for_exit(&mut child, Duration::from_secs(10)).await?;
    match exit {
        Some(status) => Ok(status.code().unwrap_or(-1)),
        None => {
            cleanup(&mut child);
            Err("fn probe did not exit".to_string())
        }
    }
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
