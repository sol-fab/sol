use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

enum Message {
    Line(String),
    Flush(oneshot::Sender<()>),
}

/// A background Loki pusher. Records are serialised by the caller; this type
/// only owns the stream labels and the HTTP push.
#[derive(Clone)]
pub struct LokiPusher {
    sender: mpsc::UnboundedSender<Message>,
}

impl LokiPusher {
    pub fn new(url: String, labels: Vec<(String, String)>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let endpoint = format!("{}/loki/api/v1/push", url.trim_end_matches('/'));
        // `Obs::from_env` is normally called inside a Tokio runtime. If it is
        // not, the sender still exists but no task consumes it; a process
        // outside a Sol manifest simply has no hosted log pipeline.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let client = reqwest::Client::new();
                while let Some(message) = receiver.recv().await {
                    match message {
                        Message::Line(line) => {
                            let timestamp = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|duration| duration.as_nanos().to_string())
                                .unwrap_or_default();
                            let mut stream = serde_json::Map::new();
                            for (key, value) in &labels {
                                stream.insert(key.clone(), value.clone().into());
                            }
                            let body = serde_json::json!({
                                "streams": [{
                                    "stream": stream,
                                    "values": [[timestamp, line]]
                                }]
                            });
                            if let Err(error) = client
                                .post(&endpoint)
                                .header("content-type", "application/json")
                                .json(&body)
                                .send()
                                .await
                            {
                                eprintln!("sol-obs: loki push failed: {error}");
                            }
                        }
                        Message::Flush(reply) => {
                            let _ = reply.send(());
                        }
                    }
                }
            });
        }
        Self { sender }
    }

    pub fn log(&self, _level: Level, line: &str) {
        let _ = self.sender.send(Message::Line(line.to_string()));
    }

    /// Wait until every record queued before this call has been attempted.
    pub async fn flush(&self) {
        let (reply, done) = oneshot::channel();
        if self.sender.send(Message::Flush(reply)).is_ok() {
            let _ = done.await;
        }
    }
}
