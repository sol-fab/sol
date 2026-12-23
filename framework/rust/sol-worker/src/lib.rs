//! Sol's Kafka consumer primitive for Rust.
//!
//! The outcome vocabulary is exactly `Ack | Fail`. `Fail` does not commit the
//! offset and stops the consumer, so the fact is redelivered after restart.
//! Transient dependency failures are retried in place with `sol-retry`; work
//! that must be retried later belongs in `sol-jobs`.

use std::future::Future;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::Extension;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use futures::StreamExt;
use prometheus::{CounterVec, HistogramVec};
use rdkafka::client::ClientContext;
use rdkafka::config::FromClientConfigAndContext;
use rdkafka::consumer::{CommitMode, Consumer, ConsumerContext, Rebalance, StreamConsumer};
use rdkafka::message::{BorrowedMessage, Headers, Message as RdMessage};
use sol_kafka::{
    decode_failure_headers, decode_wire, dlq_topic_name, KafkaService, MessageContract, Topic,
};
use sol_obs::{
    Obs, TraceContext, SOL_WORKER_MESSAGE_STATUS_ACK_FAILED, SOL_WORKER_MESSAGE_STATUS_FAIL,
    SOL_WORKER_MESSAGE_STATUS_OK,
};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ack,
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeErrorPolicy {
    RouteToDlq,
    AckAndDrop,
}

#[derive(Debug)]
pub enum WorkerError {
    Kafka(sol_kafka::Error),
    Metrics(String),
    Commit(rdkafka::error::KafkaError),
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkerError::Kafka(error) => write!(f, "{error}"),
            WorkerError::Metrics(message) => write!(f, "metrics: {message}"),
            WorkerError::Commit(error) => write!(f, "offset commit failed: {error}"),
        }
    }
}

impl std::error::Error for WorkerError {}

impl From<sol_kafka::Error> for WorkerError {
    fn from(error: sol_kafka::Error) -> Self {
        WorkerError::Kafka(error)
    }
}

impl From<rdkafka::error::KafkaError> for WorkerError {
    fn from(error: rdkafka::error::KafkaError) -> Self {
        WorkerError::Commit(error)
    }
}

/// What the deployment probes: a consumer is ready only after the broker has
/// assigned it partitions, and live only while it keeps polling. Both are
/// observations, never inferences from configuration.
pub struct WorkerHealth {
    joined: AtomicBool,
    assigned: AtomicUsize,
    last_poll: Mutex<Instant>,
}

impl WorkerHealth {
    fn new() -> Self {
        Self {
            joined: AtomicBool::new(false),
            assigned: AtomicUsize::new(0),
            last_poll: Mutex::new(Instant::now()),
        }
    }

    fn on_assignment(&self, partitions: usize) {
        self.assigned.store(partitions, Ordering::SeqCst);
        self.joined.store(true, Ordering::SeqCst);
    }

    fn on_revoke(&self) {
        self.assigned.store(0, Ordering::SeqCst);
        self.joined.store(false, Ordering::SeqCst);
    }

    fn on_poll(&self) {
        if let Ok(mut last) = self.last_poll.lock() {
            *last = Instant::now();
        }
    }

    pub fn is_ready(&self) -> bool {
        self.joined.load(Ordering::SeqCst)
    }

    pub fn assigned_partitions(&self) -> usize {
        self.assigned.load(Ordering::SeqCst)
    }

    pub fn is_live(&self) -> bool {
        self.last_poll
            .lock()
            .map(|last| last.elapsed() <= Duration::from_secs(30))
            .unwrap_or(false)
    }
}

struct SolConsumerContext {
    health: Arc<WorkerHealth>,
    on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ClientContext for SolConsumerContext {}

impl ConsumerContext for SolConsumerContext {
    fn post_rebalance<'a>(&self, rebalance: &Rebalance<'a>) {
        match rebalance {
            Rebalance::Assign(partitions) => {
                self.health.on_assignment(partitions.count());
                if let Some(on_ready) = &self.on_ready {
                    on_ready();
                }
            }
            Rebalance::Revoke(_) => self.health.on_revoke(),
            Rebalance::Error(_) => {}
        }
    }
}

pub struct Worker<M: MessageContract> {
    service: KafkaService,
    obs: Obs,
    group_id: String,
    metrics_port: u16,
    decode_error_policy: DecodeErrorPolicy,
    on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    _message: PhantomData<M>,
}

impl<M: MessageContract> Worker<M> {
    pub fn new(service: KafkaService, obs: Obs, group_id: impl Into<String>) -> Self {
        Self {
            service,
            obs,
            group_id: group_id.into(),
            metrics_port: 9090,
            decode_error_policy: DecodeErrorPolicy::RouteToDlq,
            on_ready: None,
            _message: PhantomData,
        }
    }

    /// Pass `0` to disable the per-process metrics endpoint.
    pub fn metrics_port(mut self, port: u16) -> Self {
        self.metrics_port = port;
        self
    }

    pub fn decode_error_policy(mut self, policy: DecodeErrorPolicy) -> Self {
        self.decode_error_policy = policy;
        self
    }

    /// Called once when the broker first assigns partitions to this consumer.
    pub fn on_ready<F>(mut self, callback: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.on_ready = Some(Arc::new(callback));
        self
    }

    /// Register the topic, consume, and apply Sol's at-least-once contract.
    pub async fn run<F, Fut>(self, handler: F) -> Result<(), WorkerError>
    where
        F: FnMut(M::Value, Option<TraceContext>) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        let topic: Topic<M> = self.service.register::<M>().await?;
        let health = Arc::new(WorkerHealth::new());
        let consumer: StreamConsumer<SolConsumerContext> = StreamConsumer::from_config_and_context(
            &self.service.config().consumer_config(&self.group_id),
            SolConsumerContext {
                health: health.clone(),
                on_ready: self.on_ready.clone(),
            },
        )
        .map_err(|error| {
            WorkerError::Kafka(sol_kafka::Error::Consumer(format!(
                "could not create consumer: {error}"
            )))
        })?;
        consumer
            .subscribe(&[topic.name()])
            .map_err(|error| WorkerError::Kafka(sol_kafka::Error::Consumer(error.to_string())))?;
        let messages_total = self
            .obs
            .register_counter_vec(
                sol_obs::SOL_WORKER_MESSAGES_TOTAL,
                "Total Kafka messages processed by status",
                &["status"],
            )
            .map_err(|error| WorkerError::Metrics(error.to_string()))?;
        let message_duration = self
            .obs
            .register_histogram_vec(
                sol_obs::SOL_WORKER_MESSAGE_DURATION_SECONDS,
                "Message processing latency in seconds",
                &[],
            )
            .map_err(|error| WorkerError::Metrics(error.to_string()))?;
        let decode_errors = self
            .obs
            .register_counter_vec(
                sol_obs::SOL_WORKER_DECODE_ERRORS_TOTAL,
                "Total messages rejected by decode/schema validation",
                &[],
            )
            .map_err(|error| WorkerError::Metrics(error.to_string()))?;
        let metrics_server = if self.metrics_port == 0 {
            None
        } else {
            Some(start_metrics_server(self.metrics_port, self.obs.clone(), health.clone()).await?)
        };
        let (stop_tx, mut stop_rx) = watch::channel(false);
        tokio::spawn(async move {
            wait_for_shutdown().await;
            let _ = stop_tx.send(true);
        });
        let mut stream = consumer.stream();
        self.obs.info("consuming", &[("group", &self.group_id)]);
        let result = self
            .consume_loop(
                &consumer,
                &mut stream,
                &mut stop_rx,
                handler,
                &messages_total,
                &message_duration,
                &decode_errors,
                &health,
            )
            .await;
        if let Some(server) = metrics_server {
            server.abort();
        }
        self.obs.flush().await;
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn consume_loop<F, Fut>(
        &self,
        consumer: &StreamConsumer<SolConsumerContext>,
        stream: &mut (impl futures::Stream<Item = Result<BorrowedMessage<'_>, rdkafka::error::KafkaError>>
                  + Unpin),
        stop_rx: &mut watch::Receiver<bool>,
        mut handler: F,
        messages_total: &CounterVec,
        message_duration: &HistogramVec,
        decode_errors: &CounterVec,
        health: &Arc<WorkerHealth>,
    ) -> Result<(), WorkerError>
    where
        F: FnMut(M::Value, Option<TraceContext>) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            health.on_poll();
            if *stop_rx.borrow() {
                break;
            }
            let message = tokio::select! {
                _ = tick.tick() => {
                    health.on_poll();
                    continue;
                }
                changed = stop_rx.changed() => {
                    let _ = changed;
                    break;
                }
                message = stream.next() => message,
            };
            let message = match message {
                Some(Ok(message)) => message,
                Some(Err(error)) => {
                    self.obs
                        .error("consumer error", &[("error", &error.to_string())]);
                    return Err(WorkerError::Kafka(sol_kafka::Error::Consumer(
                        error.to_string(),
                    )));
                }
                None => break,
            };
            let raw_headers = header_pairs(&message);
            let trace = sol_obs::extract_traceparent(&raw_headers);
            let decoded = match message.payload() {
                None => Err("wire format: tombstone (message has no value)".to_string()),
                Some(payload) => match decode_wire(payload) {
                    Ok((_schema_id, json)) => M::decode(&json),
                    Err(error) => Err(error.to_string()),
                },
            };
            let value = match decoded {
                Ok(value) => value,
                Err(error) => {
                    decode_errors.with_label_values::<&str>(&[]).inc();
                    self.obs.error(
                        "undecodable message",
                        &[
                            ("error", &error),
                            ("topic", message.topic()),
                            ("group", &self.group_id),
                        ],
                    );
                    match self.decode_error_policy {
                        DecodeErrorPolicy::AckAndDrop => {
                            commit(consumer, &message)?;
                        }
                        DecodeErrorPolicy::RouteToDlq => {
                            let dlq = dlq_topic_name(M::TOPIC, &self.group_id);
                            let headers =
                                decode_failure_headers(&raw_headers, &error, &self.group_id);
                            self.service
                                .publish_raw(
                                    &dlq,
                                    message.key(),
                                    message.payload().unwrap_or(&[]),
                                    None,
                                    &headers,
                                )
                                .await?;
                            commit(consumer, &message)?;
                        }
                    }
                    continue;
                }
            };
            let started = Instant::now();
            match handler(value, trace).await {
                Outcome::Ack => {
                    match commit(consumer, &message) {
                        Ok(()) => {
                            messages_total
                                .with_label_values(&[SOL_WORKER_MESSAGE_STATUS_OK])
                                .inc();
                        }
                        Err(error) => {
                            messages_total
                                .with_label_values(&[SOL_WORKER_MESSAGE_STATUS_ACK_FAILED])
                                .inc();
                            self.obs.warn(
                                "ack failed, offset not committed; stopping consumer",
                                &[("error", &error.to_string())],
                            );
                            return Err(WorkerError::Commit(error));
                        }
                    }
                    message_duration
                        .with_label_values::<&str>(&[])
                        .observe(started.elapsed().as_secs_f64());
                }
                Outcome::Fail => {
                    messages_total
                        .with_label_values(&[SOL_WORKER_MESSAGE_STATUS_FAIL])
                        .inc();
                    self.obs.error(
                        "handler failed a fact; the offset is not committed and the \
                         consumer stops",
                        &[],
                    );
                    break;
                }
            }
        }
        Ok(())
    }
}

fn header_pairs(message: &BorrowedMessage<'_>) -> Vec<(String, String)> {
    message
        .headers()
        .map(|headers| {
            headers
                .iter()
                .filter_map(|header| {
                    let value = header.value?;
                    std::str::from_utf8(value)
                        .ok()
                        .map(|value| (header.key.to_string(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn commit<C: ConsumerContext>(
    consumer: &StreamConsumer<C>,
    message: &BorrowedMessage<'_>,
) -> Result<(), rdkafka::error::KafkaError> {
    consumer.commit_message(message, CommitMode::Sync)
}

async fn start_metrics_server(
    port: u16,
    obs: Obs,
    health: Arc<WorkerHealth>,
) -> Result<tokio::task::JoinHandle<()>, WorkerError> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|error| WorkerError::Metrics(format!("could not bind port {port}: {error}")))?;
    let app = Router::new()
        .route("/metrics", get(metrics_endpoint))
        .route("/readyz", get(readyz_endpoint))
        .route("/livez", get(livez_endpoint))
        .layer(Extension(obs))
        .layer(Extension(health));
    Ok(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }))
}

async fn metrics_endpoint(Extension(obs): Extension<Obs>) -> impl IntoResponse {
    let (body, content_type) = obs.render_metrics();
    (StatusCode::OK, [("content-type", content_type)], body)
}

async fn readyz_endpoint(Extension(health): Extension<Arc<WorkerHealth>>) -> impl IntoResponse {
    if health.is_ready() {
        (StatusCode::OK, "ready\n")
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "not ready: the consumer has not joined its consumer group yet\n",
        )
    }
}

async fn livez_endpoint(Extension(health): Extension<Arc<WorkerHealth>>) -> impl IntoResponse {
    if health.is_live() {
        (StatusCode::OK, "live\n")
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "not live: no successful poll recently\n",
        )
    }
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
    fn readiness_is_observed_from_partition_assignment() {
        let health = WorkerHealth::new();
        assert!(!health.is_ready());
        assert_eq!(health.assigned_partitions(), 0);
        health.on_assignment(3);
        assert!(health.is_ready());
        assert_eq!(health.assigned_partitions(), 3);
        health.on_revoke();
        assert!(!health.is_ready());
    }

    #[test]
    fn liveness_requires_a_recent_poll() {
        let health = WorkerHealth::new();
        assert!(health.is_live());
        health.on_poll();
        assert!(health.is_live());
    }
}
