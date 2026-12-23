//! Sol's Kafka policy layer for Rust.
//!
//! The transport is `rdkafka` (the same `librdkafka` the OCaml client wraps).
//! What this crate adds on top is Sol's opinion: typed topic contracts, schema
//! registration that is a deployment step (runtimes only read the registry),
//! the Confluent wire format, the canonical DLQ topic name, and trace
//! propagation.

mod config;
mod dlq;
mod message;
mod registry;
mod service;
mod wire;

pub use config::{KafkaConfig, TopicDurability};
pub use dlq::{
    canonical_group_segment, decode_failure_headers, dlq_topic_name, HDR_DECODE_ERROR,
    HDR_ORIGIN_GROUP,
};
pub use message::MessageContract;
pub use registry::Compatibility;
pub use service::{KafkaService, Topic};
pub use wire::{decode_wire, encode_wire};

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Config(String),
    Wire(String),
    Registry(String),
    Admin(String),
    Topic(String),
    Publish(String),
    Consumer(String),
    Decode(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Config(message) => write!(f, "config: {message}"),
            Error::Wire(message) => write!(f, "wire format: {message}"),
            Error::Registry(message) => write!(f, "schema registry: {message}"),
            Error::Admin(message) => write!(f, "admin API: {message}"),
            Error::Topic(message) => write!(f, "topic: {message}"),
            Error::Publish(message) => write!(f, "publish: {message}"),
            Error::Consumer(message) => write!(f, "consumer: {message}"),
            Error::Decode(message) => write!(f, "decode: {message}"),
        }
    }
}

impl std::error::Error for Error {}

/// The `SOL_*` identity is injected by the deployment. A binary run without it
/// is not a Sol workload, so this exposes a ready-made helper for tests and
/// local processes.
pub fn topic_name(name: &str) -> Result<String, Error> {
    let valid = !name.is_empty()
        && name.len() <= 249
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if valid {
        Ok(name.to_string())
    } else {
        Err(Error::Topic(format!("invalid Kafka topic name {name:?}")))
    }
}
