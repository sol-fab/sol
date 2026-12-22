//! Sol's HTTP service primitive for Rust.

mod auth;
mod peer;
mod service;

pub use auth::{
    callers_of_projection, AuthFailure, Principal, WorkloadAuthenticator, WorkloadIdentityConfig,
};
pub use peer::Peer;
pub use service::{Lifecycle, Service};
pub use sol_obs::{Obs, TraceContext};

/// The Axum version Sol's adapter is built against. Applications should use
/// these re-exports so router, extractor and middleware types stay aligned.
pub use axum;
