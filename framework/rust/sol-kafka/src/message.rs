use serde::de::DeserializeOwned;
use serde::Serialize;

/// One typed topic contract.
///
/// The event's facts — topic, JSON schema, partition count and key — belong to
/// the contract, not the deployment. Implementations usually come from the
/// generated binding; a template supplies a stub until the unit is wired to a
/// real event.
pub trait MessageContract: Send + Sync + 'static {
    const TOPIC: &'static str;
    const SCHEMA: &'static str;
    const PARTITIONS: i32;
    type Value: Serialize + DeserializeOwned + Send + Sync + 'static;

    /// The message key, or `None` when this event carries no key. Records with
    /// the same key are handled by one consumer in publication order.
    fn key(_value: &Self::Value) -> Option<String> {
        None
    }

    fn encode(value: &Self::Value) -> Result<Vec<u8>, String> {
        serde_json::to_vec(value).map_err(|error| format!("json encode: {error}"))
    }

    fn decode(bytes: &[u8]) -> Result<Self::Value, String> {
        serde_json::from_slice(bytes).map_err(|error| format!("json decode: {error}"))
    }
}
