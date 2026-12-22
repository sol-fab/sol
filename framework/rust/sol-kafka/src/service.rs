use std::marker::PhantomData;
use std::time::Duration;

use rdkafka::admin::{AdminClient, AdminOptions, NewTopic, TopicReplication};
use rdkafka::config::FromClientConfig;
use rdkafka::consumer::StreamConsumer;
use rdkafka::error::RDKafkaErrorCode;
use rdkafka::message::{Header, OwnedHeaders};
use rdkafka::producer::{FutureProducer, FutureRecord};
use sol_obs::TraceContext;

use crate::config::{KafkaConfig, TopicDurability};
use crate::message::MessageContract;
use crate::registry::http_client;
use crate::{registry, Error};

/// A registered topic contract: the topic name, its resolved schema id, and
/// the message type that owns it.
pub struct Topic<M: MessageContract> {
    name: String,
    schema_id: u32,
    _message: PhantomData<M>,
}

impl<M: MessageContract> Clone for Topic<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            schema_id: self.schema_id,
            _message: PhantomData,
        }
    }
}

impl<M: MessageContract> Topic<M> {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn schema_id(&self) -> u32 {
        self.schema_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopicMetadata {
    Missing,
    Present {
        partitions: i32,
        replication_factor: i32,
    },
}

pub struct KafkaService {
    config: KafkaConfig,
    producer: FutureProducer,
    http: reqwest::Client,
}

impl KafkaService {
    /// Create the producer and HTTP client. This does not provision topics or
    /// touch the schema registry; `register` does that at startup.
    pub fn new(config: KafkaConfig) -> Result<Self, Error> {
        let producer = FutureProducer::from_config(&config.producer_config())
            .map_err(|error| Error::Config(format!("could not create producer: {error}")))?;
        let http = http_client(config.ssl_ca_location.as_deref())?;
        Ok(Self {
            config,
            producer,
            http,
        })
    }

    pub fn config(&self) -> &KafkaConfig {
        &self.config
    }

    /// The contract step: set the subject's compatibility to FULL and register
    /// the declared schema. This is a deployment-lifecycle write, never a
    /// runtime startup path; `register` below only reads the registry.
    pub async fn register_contract<M: MessageContract>(&self) -> Result<i32, Error> {
        let topic = crate::topic_name(M::TOPIC)?;
        registry::register(
            &self.http,
            &self.config.schema_registry_url,
            &topic,
            M::SCHEMA,
        )
        .await
    }

    /// Provision the topic and resolve the declared schema (read-only).
    ///
    /// The runtime never registers a schema or changes compatibility; that is
    /// the deployment lifecycle's contract step. A topic whose contract has
    /// not been registered fails here rather than becoming the first writer.
    pub async fn register<M: MessageContract>(&self) -> Result<Topic<M>, Error> {
        let topic = crate::topic_name(M::TOPIC)?;
        if M::PARTITIONS < 1 {
            return Err(Error::Config(format!(
                "topic '{topic}' declares {} partitions; a topic has at least one",
                M::PARTITIONS
            )));
        }
        let current = self.topic_metadata(&topic).await?;
        match current {
            TopicMetadata::Present { partitions, .. } if partitions > M::PARTITIONS => {
                return Err(Error::Topic(format!(
                    "topic '{topic}' already has {partitions} partitions; the contract \
                     declares {} and Sol never reduces a partition count",
                    M::PARTITIONS
                )));
            }
            TopicMetadata::Present {
                replication_factor, ..
            } if self.config.topic_durability == TopicDurability::SingleBrokerLoss
                && replication_factor < 3 =>
            {
                return Err(Error::Topic(format!(
                    "topic '{topic}' has replication factor {replication_factor}; \
                     single-broker-loss requires at least 3"
                )));
            }
            TopicMetadata::Missing | TopicMetadata::Present { .. } => {}
        }
        self.ensure_topic(&topic, M::PARTITIONS).await?;
        match registry::check_compatibility(
            &self.http,
            &self.config.schema_registry_url,
            &topic,
            M::SCHEMA,
        )
        .await?
        {
            registry::Compatibility::Incompatible => {
                return Err(Error::Registry(format!(
                    "schema for topic '{topic}' is not compatible with the registered version"
                )));
            }
            registry::Compatibility::Compatible | registry::Compatibility::NoSchemaRegistered => {}
        }
        let schema_id = registry::resolve(
            &self.http,
            &self.config.schema_registry_url,
            &topic,
            M::SCHEMA,
        )
        .await?;
        Ok(Topic {
            name: topic,
            schema_id: schema_id as u32,
            _message: PhantomData,
        })
    }

    async fn topic_metadata(&self, topic: &str) -> Result<TopicMetadata, Error> {
        let url = format!(
            "{}/v1/partitions/kafka/{}",
            self.config.admin_url.trim_end_matches('/'),
            topic
        );
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| Error::Admin(format!("request failed: {error}")))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(TopicMetadata::Missing);
        }
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|error| Error::Admin(format!("could not read response: {error}")))?;
        if status != reqwest::StatusCode::OK {
            return Err(Error::Admin(format!("HTTP {}: {text}", status.as_u16())));
        }
        let partitions: Vec<PartitionMetadata> = serde_json::from_str(&text)
            .map_err(|error| Error::Admin(format!("malformed topic response: {error}")))?;
        if partitions.is_empty() {
            return Err(Error::Admin(
                "topic response named no partitions".to_string(),
            ));
        }
        let replication_factor = partitions
            .iter()
            .map(|partition| partition.replicas.len() as i32)
            .min()
            .unwrap_or(0);
        Ok(TopicMetadata::Present {
            partitions: partitions.len() as i32,
            replication_factor,
        })
    }

    async fn ensure_topic(&self, topic: &str, partitions: i32) -> Result<(), Error> {
        let admin = AdminClient::from_config(&self.config.base_client_config())
            .map_err(|error| Error::Admin(format!("could not create admin client: {error}")))?;
        let new_topic = NewTopic::new(
            topic,
            partitions,
            TopicReplication::Fixed(self.config.replication_factor()),
        );
        let results = admin
            .create_topics(std::iter::once(&new_topic), &AdminOptions::new())
            .await
            .map_err(|error| Error::Admin(format!("create topic: {error}")))?;
        for result in results {
            match result {
                Ok(_) => {}
                Err((name, RDKafkaErrorCode::TopicAlreadyExists)) => {
                    let _ = name;
                }
                Err((name, code)) => {
                    return Err(Error::Admin(format!("create topic '{name}': {code:?}")));
                }
            }
        }
        Ok(())
    }

    /// Encode and publish a typed message. Trace context, when supplied, is
    /// serialised as a W3C `traceparent` Kafka message header.
    pub async fn publish<M: MessageContract>(
        &self,
        topic: &Topic<M>,
        value: &M::Value,
        trace: Option<&TraceContext>,
    ) -> Result<(), Error> {
        let payload = M::encode(value).map_err(Error::Decode)?;
        let framed = crate::encode_wire(topic.schema_id(), &payload);
        let key = M::key(value);
        let mut headers = OwnedHeaders::new();
        if let Some(context) = trace {
            let traceparent = context.header_value();
            headers = headers.insert(Header {
                key: "traceparent",
                value: Some(traceparent.as_str()),
            });
        }
        let mut record = FutureRecord::<str, [u8]>::to(topic.name()).payload(framed.as_slice());
        if let Some(key) = key.as_deref() {
            record = record.key(key);
        }
        record = record.headers(headers);
        self.producer
            .send(record, Duration::from_secs(10))
            .await
            .map_err(|(error, _)| Error::Publish(error.to_string()))?;
        Ok(())
    }

    /// Publish raw bytes (used by the DLQ relay and contract tooling).
    pub async fn publish_raw(
        &self,
        topic: &str,
        key: Option<&[u8]>,
        payload: &[u8],
        trace: Option<&TraceContext>,
        headers: &[(String, String)],
    ) -> Result<(), Error> {
        let mut owned = OwnedHeaders::new();
        for (name, value) in headers {
            owned = owned.insert(Header {
                key: name.as_str(),
                value: Some(value.as_str()),
            });
        }
        if let Some(context) = trace {
            let traceparent = context.header_value();
            owned = owned.insert(Header {
                key: "traceparent",
                value: Some(traceparent.as_str()),
            });
        }
        let mut record = FutureRecord::<[u8], [u8]>::to(topic).payload(payload);
        if let Some(key) = key {
            record = record.key(key);
        }
        record = record.headers(owned);
        self.producer
            .send(record, Duration::from_secs(10))
            .await
            .map_err(|(error, _)| Error::Publish(error.to_string()))?;
        Ok(())
    }

    /// Create a consumer configured for Sol's at-least-once semantics:
    /// offsets are committed explicitly with `commit_message`, and a new group
    /// starts from the earliest retained offset.
    pub fn consumer(&self, group_id: &str) -> Result<StreamConsumer, Error> {
        StreamConsumer::from_config(&self.config.consumer_config(group_id))
            .map_err(|error| Error::Consumer(format!("could not create consumer: {error}")))
    }
}

#[derive(Deserialize, Debug)]
struct PartitionMetadata {
    replicas: Vec<Replica>,
}

#[derive(Deserialize, Debug)]
struct Replica {
    #[allow(dead_code)]
    node_id: i32,
}

use serde::Deserialize;
