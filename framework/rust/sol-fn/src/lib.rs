//! Sol's run-once function primitive for Rust.
//!
//! A function runs exactly once and exits. The trigger is configuration
//! (Kubernetes CronJob), not code. Exit codes and signals follow the same
//! contract as the OCaml `sol-fn`: 0 on success, the caller's non-zero on
//! failure, and 130 on `SIGTERM`/`SIGINT`.

use std::future::Future;
use std::time::{Duration, Instant};

use sol_obs::Obs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FunctionError {
    Failed(String),
    Signalled,
}

impl std::fmt::Display for FunctionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FunctionError::Failed(message) => write!(f, "{message}"),
            FunctionError::Signalled => write!(f, "terminated by signal"),
        }
    }
}

impl std::error::Error for FunctionError {}

pub struct Function {
    obs: Obs,
}

impl Function {
    pub fn new(obs: Obs) -> Self {
        Self { obs }
    }

    /// Run `operation` once, recording and pushing metrics.
    pub async fn run<Fut>(self, operation: Fut) -> Result<(), FunctionError>
    where
        Fut: Future<Output = Result<(), String>>,
    {
        let invocations = self
            .obs
            .register_counter_vec(
                "sol_fn_invocations_total",
                "Total function invocations by status",
                &["status"],
            )
            .map_err(|error| FunctionError::Failed(error.to_string()))?;
        let duration = self
            .obs
            .register_histogram_vec(
                "sol_fn_duration_seconds",
                "Function run duration in seconds",
                &[],
            )
            .map_err(|error| FunctionError::Failed(error.to_string()))?;
        let started = Instant::now();
        tokio::pin!(operation);
        let outcome = tokio::select! {
            result = &mut operation => Some(result),
            _ = wait_for_shutdown() => None,
        };
        duration
            .with_label_values::<&str>(&[])
            .observe(started.elapsed().as_secs_f64());
        let (status, result) = match outcome {
            Some(Ok(())) => ("ok", Ok(())),
            Some(Err(message)) => ("error", Err(FunctionError::Failed(message))),
            None => ("cancelled", Err(FunctionError::Signalled)),
        };
        invocations.with_label_values(&[status]).inc();
        self.push_metrics().await;
        self.obs.flush().await;
        result
    }

    async fn push_metrics(&self) {
        let Some(url) = std::env::var("PUSHGATEWAY_URL")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        else {
            return;
        };
        let job = std::env::var("SOL_PUSHGATEWAY_JOB")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "sol-fn".to_string());
        let endpoint = format!(
            "{}/metrics/job/{}",
            url.trim_end_matches('/'),
            encode_segment(&job)
        );
        let (body, _) = self.obs.render_metrics();
        if body.is_empty() {
            return;
        }
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
        {
            Ok(client) => client,
            Err(error) => {
                self.obs.warn(
                    "sol-fn: could not build push client; continuing",
                    &[("error", &error.to_string())],
                );
                return;
            }
        };
        if let Err(error) = client.put(endpoint).body(body).send().await {
            self.obs.warn(
                "sol-fn: push failed; continuing",
                &[("error", &error.to_string())],
            );
        }
    }
}

fn encode_segment(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(terminate) => terminate,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_pushgateway_job_segment() {
        assert_eq!(encode_segment("default.invoice-fn"), "default.invoice-fn");
        assert_eq!(encode_segment("a/b c"), "a%2Fb%20c");
    }

    #[tokio::test]
    async fn a_failed_function_reports_its_message() {
        let function = Function::new(Obs::from_env("test-fn"));
        let result = function.run(async { Err("boom".to_string()) }).await;
        assert_eq!(result, Err(FunctionError::Failed("boom".to_string())));
    }

    #[tokio::test]
    async fn a_successful_function_finishes_without_a_pushgateway() {
        std::env::remove_var("PUSHGATEWAY_URL");
        let function = Function::new(Obs::from_env("test-fn"));
        assert_eq!(function.run(async { Ok(()) }).await, Ok(()));
    }
}
