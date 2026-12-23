use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Extension, MatchedPath, Request};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use prometheus::{CounterVec, HistogramVec};
use sol_obs::{http_method_label, route_label, status_class, TraceContext, UNMATCHED_ROUTE};

use crate::auth::{AuthFailure, Principal, WorkloadAuthenticator};
use crate::Obs;

pub struct Lifecycle {
    ready: AtomicBool,
}

impl Lifecycle {
    fn new() -> Self {
        Self {
            ready: AtomicBool::new(true),
        }
    }

    pub fn begin_shutdown(&self) {
        self.ready.store(false, Ordering::SeqCst);
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
}

struct AppState {
    obs: Obs,
    lifecycle: Arc<Lifecycle>,
    auth: WorkloadAuthenticator,
    external_paths: HashSet<String>,
    requests_total: CounterVec,
    request_duration: HistogramVec,
}

/// The `-svc` primitive: an HTTP server owning Sol's lifecycle contract.
///
/// `Service` owns the built-in `/healthz`, `/readyz` and `/metrics` endpoints,
/// structured shutdown (stop reporting ready, keep serving for the shutdown
/// delay, then drain in-flight requests up to the bound), request metrics, and
/// the default Sol workload-identity gate. Application routes are added as an
/// ordinary Axum `Router`; a route is made external only by declaring its path
/// with [`Service::external`].
pub struct Service {
    obs: Obs,
    routes: Router,
    external_paths: HashSet<String>,
    port: Option<u16>,
    shutdown_delay: Duration,
    drain_timeout: Duration,
}

impl Service {
    pub fn new(obs: Obs) -> Self {
        Self {
            obs,
            routes: Router::new(),
            external_paths: HashSet::new(),
            port: None,
            shutdown_delay: Duration::from_secs(5),
            drain_timeout: Duration::from_secs(30),
        }
    }

    pub fn routes(mut self, routes: Router) -> Self {
        self.routes = routes;
        self
    }

    /// Mark an application route as external to the Sol workload-identity
    /// boundary. Customer authentication remains the application's; there is
    /// no public default.
    pub fn external(mut self, path: impl Into<String>) -> Self {
        self.external_paths.insert(path.into());
        self
    }

    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    pub fn shutdown_delay_s(mut self, seconds: u64) -> Self {
        self.shutdown_delay = Duration::from_secs(seconds);
        self
    }

    pub fn drain_timeout_s(mut self, seconds: u64) -> Self {
        self.drain_timeout = Duration::from_secs(seconds);
        self
    }

    pub async fn run(self) -> Result<(), String> {
        let Service {
            obs,
            routes,
            external_paths,
            port,
            shutdown_delay,
            drain_timeout,
        } = self;
        let requests_total = obs
            .register_counter_vec(
                sol_obs::SOL_SVC_REQUESTS_TOTAL,
                "Total HTTP requests by method, route, and HTTP status class",
                &["method", "route", "status_class"],
            )
            .map_err(|error| format!("could not register request counter: {error}"))?;
        let request_duration = obs
            .register_histogram_vec(
                sol_obs::SOL_SVC_REQUEST_DURATION_SECONDS,
                "HTTP request latency in seconds by method and route",
                &["method", "route"],
            )
            .map_err(|error| format!("could not register request histogram: {error}"))?;
        let state = Arc::new(AppState {
            obs,
            lifecycle: Arc::new(Lifecycle::new()),
            auth: WorkloadAuthenticator::from_env(),
            external_paths,
            requests_total,
            request_duration,
        });
        let app = Router::new()
            .route("/healthz", get(healthz))
            .route("/readyz", get(readyz))
            .route("/metrics", get(metrics))
            .merge(routes)
            .layer(Extension(state.clone()))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                authorize_and_observe,
            ));
        let port = resolve_port(port)?;
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
            .await
            .map_err(|error| format!("could not bind port {port}: {error}"))?;
        state.obs.info("listening", &[("port", &port.to_string())]);
        let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let lifecycle = state.lifecycle.clone();
        tokio::spawn(async move {
            wait_for_shutdown().await;
            lifecycle.begin_shutdown();
            let _ = started_tx.send(());
            tokio::time::sleep(shutdown_delay).await;
            let _ = shutdown_tx.send(());
        });
        let serve = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        let total = shutdown_delay + drain_timeout;
        let result = tokio::select! {
            result = serve => result.map_err(|error| format!("server error: {error}")),
            _ = async move {
                let _ = started_rx.await;
                tokio::time::sleep(total).await;
            } => {
                state.obs.warn("drain timeout exceeded", &[]);
                Ok(())
            }
        };
        state.obs.flush().await;
        result
    }
}

fn resolve_port(override_port: Option<u16>) -> Result<u16, String> {
    if let Some(port) = override_port {
        return Ok(port);
    }
    match std::env::var("PORT") {
        Err(_) => Ok(8080),
        Ok(value) => {
            let value = value.trim();
            if value.is_empty() {
                Ok(8080)
            } else {
                value
                    .parse::<u16>()
                    .map_err(|_| format!("PORT={value:?} is not a valid port number"))
            }
        }
    }
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, "ok")
}

async fn readyz(Extension(state): Extension<Arc<AppState>>) -> impl IntoResponse {
    if state.lifecycle.is_ready() {
        (StatusCode::OK, "ready")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "shutting down")
    }
}

async fn metrics(Extension(state): Extension<Arc<AppState>>) -> impl IntoResponse {
    let (body, content_type) = state.obs.render_metrics();
    (StatusCode::OK, [("content-type", content_type)], body)
}

async fn authorize_and_observe(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    mut request: Request,
    next: Next,
) -> Response {
    let method = http_method_label(request.method().as_str());
    let path = request.uri().path().to_string();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| route_label(matched.as_str()))
        .unwrap_or_else(|| UNMATCHED_ROUTE.to_string());
    let builtin = matches!(path.as_str(), "/healthz" | "/readyz" | "/metrics");
    let external = state.external_paths.contains(&path);
    let mut principal = Principal::Public;
    if !builtin && !external {
        let authorization = request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok());
        match state.auth.authorize(authorization).await {
            Ok(authenticated) => principal = authenticated,
            Err(failure) => return failure_response(failure),
        }
    }
    request.extensions_mut().insert(principal);
    let trace = request
        .headers()
        .get("traceparent")
        .and_then(|value| value.to_str().ok())
        .and_then(TraceContext::parse)
        .unwrap_or_else(TraceContext::new_trace);
    request.extensions_mut().insert(trace);
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status().as_u16();
    let class = status_class(status);
    state
        .requests_total
        .with_label_values(&[method, &route, &class])
        .inc();
    state
        .request_duration
        .with_label_values(&[method, &route])
        .observe(started.elapsed().as_secs_f64());
    response
}

fn failure_response(failure: AuthFailure) -> Response {
    match failure {
        AuthFailure::Unauthorized(message) => (StatusCode::UNAUTHORIZED, message).into_response(),
        AuthFailure::Forbidden(message) => (StatusCode::FORBIDDEN, message).into_response(),
        AuthFailure::ServerError(message) => {
            (StatusCode::INTERNAL_SERVER_ERROR, message).into_response()
        }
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
