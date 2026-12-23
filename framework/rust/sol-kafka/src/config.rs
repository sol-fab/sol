use rdkafka::config::ClientConfig;

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopicDurability {
    BrokerDefault,
    SingleBrokerLoss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KafkaConfig {
    pub brokers: Vec<String>,
    pub schema_registry_url: String,
    pub admin_url: String,
    pub linger_ms: u64,
    pub topic_durability: TopicDurability,
    pub security_protocol: String,
    pub ssl_ca_location: Option<String>,
    pub sasl_mechanism: Option<String>,
    pub sasl_username: Option<String>,
    pub sasl_password: Option<String>,
}

impl KafkaConfig {
    /// Read the Kafka substrate from the environment.
    ///
    /// Every address is required — nothing defaults to localhost. The security
    /// posture is required as well: an absent `KAFKA_SECURITY_PROTOCOL` is an
    /// error, never an implicit plaintext default (SEC-007).
    pub fn from_env() -> Result<Self, Error> {
        let required = ["KAFKA_BROKERS", "SCHEMA_REGISTRY_URL", "REDPANDA_ADMIN_URL"];
        let missing: Vec<&str> = required
            .iter()
            .copied()
            .filter(|name| setting(name).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(Error::Config(format!(
                "{} not set: state the Kafka substrate addresses explicitly",
                missing.join(", ")
            )));
        }
        let security_protocol = setting("KAFKA_SECURITY_PROTOCOL").ok_or_else(|| {
            Error::Config(
                "KAFKA_SECURITY_PROTOCOL is not set: state the Kafka transport posture \
                 explicitly (plaintext | ssl | sasl_plaintext | sasl_ssl)"
                    .to_string(),
            )
        })?;
        let protocol = security_protocol.to_ascii_lowercase();
        if !matches!(
            protocol.as_str(),
            "plaintext" | "ssl" | "sasl_plaintext" | "sasl_ssl"
        ) {
            return Err(Error::Config(format!(
                "unknown KAFKA_SECURITY_PROTOCOL {security_protocol:?} (expected \
                 plaintext, ssl, sasl_plaintext, or sasl_ssl)"
            )));
        }
        let uses_sasl = protocol.starts_with("sasl_");
        let sasl_mechanism = if uses_sasl {
            let mechanism = setting("KAFKA_SASL_MECHANISM").ok_or_else(|| {
                Error::Config("KAFKA_SASL_MECHANISM required for SASL protocols".to_string())
            })?;
            if !matches!(
                mechanism.to_ascii_uppercase().as_str(),
                "PLAIN" | "SCRAM-SHA-256" | "SCRAM-SHA-512"
            ) {
                return Err(Error::Config(format!(
                    "unknown KAFKA_SASL_MECHANISM {mechanism:?} (expected PLAIN, \
                     SCRAM-SHA-256, or SCRAM-SHA-512)"
                )));
            }
            Some(mechanism)
        } else {
            None
        };
        let sasl_username = if uses_sasl {
            Some(setting("KAFKA_SASL_USERNAME").ok_or_else(|| {
                Error::Config("KAFKA_SASL_USERNAME required for SASL protocols".to_string())
            })?)
        } else {
            None
        };
        let sasl_password = if uses_sasl {
            Some(setting("KAFKA_SASL_PASSWORD").ok_or_else(|| {
                Error::Config("KAFKA_SASL_PASSWORD required for SASL protocols".to_string())
            })?)
        } else {
            None
        };
        let topic_durability = match setting("SOL_KAFKA_DURABILITY") {
            None => TopicDurability::BrokerDefault,
            Some(value) if value == "broker-default" => TopicDurability::BrokerDefault,
            Some(value) if value == "single-broker-loss" => TopicDurability::SingleBrokerLoss,
            Some(value) => {
                return Err(Error::Config(format!(
                    "unknown SOL_KAFKA_DURABILITY {value:?} (expected broker-default \
                     or single-broker-loss)"
                )))
            }
        };
        let brokers = setting("KAFKA_BROKERS")
            .map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|broker| !broker.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if brokers.is_empty() {
            return Err(Error::Config("KAFKA_BROKERS names no broker".to_string()));
        }
        Ok(Self {
            brokers,
            schema_registry_url: setting("SCHEMA_REGISTRY_URL").unwrap_or_default(),
            admin_url: setting("REDPANDA_ADMIN_URL").unwrap_or_default(),
            linger_ms: 50,
            topic_durability,
            security_protocol: protocol,
            ssl_ca_location: setting("KAFKA_SSL_CA_LOCATION"),
            sasl_mechanism,
            sasl_username,
            sasl_password,
        })
    }

    pub fn base_client_config(&self) -> ClientConfig {
        let mut config = ClientConfig::new();
        config.set("bootstrap.servers", self.brokers.join(","));
        config.set("security.protocol", &self.security_protocol);
        if let Some(ca) = &self.ssl_ca_location {
            config.set("ssl.ca.location", ca);
        }
        if let Some(mechanism) = &self.sasl_mechanism {
            config.set("sasl.mechanism", mechanism);
        }
        if let Some(username) = &self.sasl_username {
            config.set("sasl.username", username);
        }
        if let Some(password) = &self.sasl_password {
            config.set("sasl.password", password);
        }
        config
    }

    pub fn producer_config(&self) -> ClientConfig {
        let mut config = self.base_client_config();
        config.set("enable.idempotence", "true");
        config.set("linger.ms", self.linger_ms.to_string());
        config
    }

    pub fn consumer_config(&self, group_id: &str) -> ClientConfig {
        let mut config = self.base_client_config();
        config.set("group.id", group_id);
        config.set("enable.auto.commit", "false");
        config.set("enable.auto.offset.store", "false");
        config.set("auto.offset.reset", "earliest");
        config.set("enable.partition.eof", "false");
        config
    }

    pub fn replication_factor(&self) -> i32 {
        match self.topic_durability {
            TopicDurability::BrokerDefault => 1,
            TopicDurability::SingleBrokerLoss => 3,
        }
    }
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_security_posture_is_required() {
        std::env::remove_var("KAFKA_SECURITY_PROTOCOL");
        std::env::set_var("KAFKA_BROKERS", "localhost:9092");
        std::env::set_var("SCHEMA_REGISTRY_URL", "http://localhost:8081");
        std::env::set_var("REDPANDA_ADMIN_URL", "http://localhost:9644");
        assert!(matches!(KafkaConfig::from_env(), Err(Error::Config(_))));
    }
}
