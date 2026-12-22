use serde::{Deserialize, Serialize};
use sol_kafka::{KafkaConfig, KafkaService, MessageContract};
use sol_obs::Obs;
use sol_worker::{Outcome, Worker};

#[derive(Debug, Serialize, Deserialize)]
struct Event {
    id: String,
}

// Replace this stub with the real event contract. The topic's schema must be
// registered by the workspace's contract step before this worker starts.
impl MessageContract for Event {
    const TOPIC: &'static str = "{{domain}}-{{name}}-events";
    const SCHEMA: &'static str =
        r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}"#;
    const PARTITIONS: i32 = 3;
    type Value = Event;

    fn key(value: &Self::Value) -> Option<String> {
        Some(value.id.clone())
    }
}

#[tokio::main]
async fn main() {
    let obs = Obs::from_env("{{binary}}");
    let config = match KafkaConfig::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("kafka config: {error}");
            std::process::exit(1);
        }
    };
    let service = match KafkaService::new(config) {
        Ok(service) => service,
        Err(error) => {
            eprintln!("kafka service: {error}");
            std::process::exit(1);
        }
    };
    let worker = Worker::<Event>::new(service, obs, "{{domain}}-{{name}}-worker");
    if let Err(error) = worker
        .run(|event, _trace| async move {
            println!("[{{binary}}] received id={}", event.id);
            Outcome::Ack
        })
        .await
    {
        eprintln!("{{binary}}: {error}");
        std::process::exit(1);
    }
}
