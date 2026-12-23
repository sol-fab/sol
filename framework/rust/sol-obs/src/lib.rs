//! Sol's observability facade for Rust.
//!
//! The facade owns the conventions an application must not reimplement:
//! semantic workload identity from the `SOL_*` environment variables, W3C
//! `traceparent` propagation, metric vocabulary, and the log/Loki push shape.

mod identity;
mod loki;
mod metrics;
mod trace;

pub use identity::{WorkloadIdentity, TAXONOMY};
pub use loki::Level;
pub use metrics::{
    http_method_label, route_label, status_class, SOL_SVC_HTTP_METHODS, SOL_SVC_REQUESTS_TOTAL,
    SOL_SVC_REQUEST_DURATION_SECONDS, SOL_SVC_STATUS_CLASSES, SOL_WORKER_DECODE_ERRORS_TOTAL,
    SOL_WORKER_MESSAGES_TOTAL, SOL_WORKER_MESSAGE_DURATION_SECONDS, SOL_WORKER_MESSAGE_STATUSES,
    SOL_WORKER_MESSAGE_STATUS_ACK_FAILED, SOL_WORKER_MESSAGE_STATUS_FAIL,
    SOL_WORKER_MESSAGE_STATUS_OK, UNMATCHED_ROUTE,
};
pub use trace::{extract_traceparent, inject_traceparent, TraceContext};

use std::sync::Arc;

use prometheus::{CounterVec, HistogramVec, Registry};

/// A handle to the Sol observability backend.
///
/// `Obs` is cheap to clone and safe to share across tasks. A process that runs
/// outside a Sol manifest still gets structured stdout logs and metrics; it
/// simply has no Loki push target unless `LOKI_URL` is set.
#[derive(Clone)]
pub struct Obs {
    inner: Arc<ObsInner>,
}

struct ObsInner {
    identity: Vec<(String, String)>,
    service: String,
    registry: Registry,
    loki: Option<loki::LokiPusher>,
}

impl Obs {
    /// Build the observability handle from the process environment.
    ///
    /// `service` is the fallback used when `SOL_SERVICE` is absent (a local
    /// demo or `cargo run`); when `SOL_SERVICE` is present it always wins.
    pub fn from_env(service: &str) -> Self {
        let identity = WorkloadIdentity::from_env().fields;
        let service = identity
            .iter()
            .find(|(key, _)| key == "service")
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| service.to_string());
        let mut fields = vec![("service".to_string(), service.clone())];
        fields.extend(identity.iter().filter(|(key, _)| key != "service").cloned());
        let labels: Vec<(String, String)> = fields.clone();
        let loki = setting("LOKI_URL").map(|url| {
            let mut all = labels.clone();
            all.sort_by(|a, b| a.0.cmp(&b.0));
            loki::LokiPusher::new(url, all)
        });
        Self {
            inner: Arc::new(ObsInner {
                identity: fields,
                service,
                registry: Registry::new(),
                loki,
            }),
        }
    }

    /// The semantic identity labels this process carries.
    pub fn identity(&self) -> &[(String, String)] {
        &self.inner.identity
    }

    pub fn service(&self) -> &str {
        &self.inner.service
    }

    /// Register a labelled counter with the process registry.
    pub fn register_counter_vec(
        &self,
        name: &str,
        help: &str,
        labels: &[&str],
    ) -> Result<CounterVec, prometheus::Error> {
        let counter = CounterVec::new(prometheus::Opts::new(name, help), labels)?;
        self.inner.registry.register(Box::new(counter.clone()))?;
        Ok(counter)
    }

    /// Register a labelled histogram with the process registry.
    pub fn register_histogram_vec(
        &self,
        name: &str,
        help: &str,
        labels: &[&str],
    ) -> Result<HistogramVec, prometheus::Error> {
        let histogram = HistogramVec::new(prometheus::HistogramOpts::new(name, help), labels)?;
        self.inner.registry.register(Box::new(histogram.clone()))?;
        Ok(histogram)
    }

    /// Render the registry in Prometheus text format.
    pub fn render_metrics(&self) -> (String, &'static str) {
        (
            prometheus::TextEncoder::new()
                .encode_to_string(&self.inner.registry.gather())
                .unwrap_or_default(),
            prometheus::TEXT_FORMAT,
        )
    }

    /// Emit a structured log line to stdout and, when configured, Loki.
    pub fn log(&self, level: Level, message: &str, fields: &[(&str, &str)]) {
        let mut line = serde_json::Map::new();
        line.insert("level".to_string(), level.as_str().into());
        line.insert("message".to_string(), message.into());
        for (key, value) in self.inner.identity.iter() {
            line.insert(key.clone(), value.clone().into());
        }
        for (key, value) in fields {
            line.insert((*key).to_string(), (*value).to_string().into());
        }
        let rendered = serde_json::Value::Object(line).to_string();
        println!("{rendered}");
        if let Some(loki) = &self.inner.loki {
            loki.log(level, &rendered);
        }
    }

    pub fn info(&self, message: &str, fields: &[(&str, &str)]) {
        self.log(Level::Info, message, fields);
    }

    pub fn warn(&self, message: &str, fields: &[(&str, &str)]) {
        self.log(Level::Warn, message, fields);
    }

    pub fn error(&self, message: &str, fields: &[(&str, &str)]) {
        self.log(Level::Error, message, fields);
    }

    /// Flush queued Loki records and wait for the HTTP attempts to finish.
    pub async fn flush(&self) {
        if let Some(loki) = &self.inner.loki {
            loki.flush().await;
        }
    }
}

pub(crate) fn setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}
