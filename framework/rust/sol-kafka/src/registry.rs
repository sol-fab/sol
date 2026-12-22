use reqwest::StatusCode;
use serde_json::Value;

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Compatible,
    Incompatible,
    NoSchemaRegistered,
}

pub fn subject_name(topic: &str) -> String {
    format!("{topic}-value")
}

pub(crate) fn http_client(ca_file: Option<&str>) -> Result<reqwest::Client, Error> {
    let mut builder = reqwest::Client::builder();
    if let Some(path) = ca_file {
        let pem = std::fs::read(path)
            .map_err(|error| Error::Registry(format!("could not read CA {path}: {error}")))?;
        let certificates = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|error| Error::Registry(format!("could not parse CA {path}: {error}")))?;
        for certificate in certificates {
            builder = builder.add_root_certificate(certificate);
        }
    }
    builder
        .build()
        .map_err(|error| Error::Registry(format!("could not build HTTP client: {error}")))
}

/// Check whether `schema` is compatible with the latest registered version.
/// A registry 404 is "nothing registered yet" only when the body says the
/// subject/version is missing; any other 404 is an error.
pub async fn check_compatibility(
    client: &reqwest::Client,
    registry_url: &str,
    topic: &str,
    schema: &str,
) -> Result<Compatibility, Error> {
    let subject = subject_name(topic);
    let url = format!(
        "{}/compatibility/subjects/{subject}/versions/latest",
        registry_url.trim_end_matches('/')
    );
    let body = serde_json::json!({ "schemaType": "JSON", "schema": schema });
    let response = client
        .post(url)
        .header("content-type", "application/vnd.schemaregistry.v1+json")
        .json(&body)
        .send()
        .await
        .map_err(|error| Error::Registry(format!("connection failed: {error}")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| Error::Registry(format!("could not read response: {error}")))?;
    if status == StatusCode::OK {
        let json: Value = serde_json::from_str(&text)
            .map_err(|error| Error::Registry(format!("json parse error: {error}")))?;
        return match json.get("is_compatible").and_then(Value::as_bool) {
            Some(true) => Ok(Compatibility::Compatible),
            Some(false) => Ok(Compatibility::Incompatible),
            None => Err(Error::Registry(format!(
                "unexpected compatibility response: {text}"
            ))),
        };
    }
    if status == StatusCode::NOT_FOUND && is_subject_not_found(&text) {
        return Ok(Compatibility::NoSchemaRegistered);
    }
    Err(Error::Registry(format!("HTTP {}: {text}", status.as_u16())))
}

fn is_subject_not_found(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|json| json.get("error_code").and_then(Value::as_i64))
        .is_some_and(|code| code == 40401 || code == 40402)
}

/// The only registry write path: set the subject's compatibility to `FULL`,
/// then register the declared schema. Registration is a deployment step.
pub async fn register(
    client: &reqwest::Client,
    registry_url: &str,
    topic: &str,
    schema: &str,
) -> Result<i32, Error> {
    let subject = subject_name(topic);
    let base = registry_url.trim_end_matches('/');
    let compatibility = client
        .put(format!("{base}/config/{subject}"))
        .header("content-type", "application/vnd.schemaregistry.v1+json")
        .json(&serde_json::json!({ "compatibility": "FULL" }))
        .send()
        .await
        .map_err(|error| Error::Registry(format!("set compatibility: {error}")))?;
    if !matches!(
        compatibility.status(),
        StatusCode::OK | StatusCode::NO_CONTENT
    ) {
        let status = compatibility.status();
        let text = compatibility.text().await.unwrap_or_default();
        return Err(Error::Registry(format!(
            "set compatibility: HTTP {}: {text}",
            status.as_u16()
        )));
    }
    let registration = client
        .post(format!("{base}/subjects/{subject}/versions"))
        .header("content-type", "application/vnd.schemaregistry.v1+json")
        .json(&serde_json::json!({ "schemaType": "JSON", "schema": schema }))
        .send()
        .await
        .map_err(|error| Error::Registry(format!("connect: {error}")))?;
    let status = registration.status();
    let text = registration
        .text()
        .await
        .map_err(|error| Error::Registry(format!("could not read response: {error}")))?;
    if status != StatusCode::OK && status != StatusCode::CREATED {
        return Err(Error::Registry(format!("HTTP {}: {text}", status.as_u16())));
    }
    decode_id(&text)
}

/// Read-only lookup: require the declared schema to be the registered one and
/// return its id. Never writes.
pub async fn resolve(
    client: &reqwest::Client,
    registry_url: &str,
    topic: &str,
    schema: &str,
) -> Result<i32, Error> {
    let subject = subject_name(topic);
    let response = client
        .post(format!(
            "{}/subjects/{subject}",
            registry_url.trim_end_matches('/')
        ))
        .header("content-type", "application/vnd.schemaregistry.v1+json")
        .json(&serde_json::json!({ "schemaType": "JSON", "schema": schema }))
        .send()
        .await
        .map_err(|error| Error::Registry(format!("connect: {error}")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| Error::Registry(format!("could not read response: {error}")))?;
    if status == StatusCode::OK {
        return decode_id(&text);
    }
    if status == StatusCode::NOT_FOUND {
        return Err(Error::Registry(format!(
            "subject '{subject}' has no registered schema matching the declared contract"
        )));
    }
    Err(Error::Registry(format!("HTTP {}: {text}", status.as_u16())))
}

fn decode_id(text: &str) -> Result<i32, Error> {
    let json: Value = serde_json::from_str(text)
        .map_err(|error| Error::Registry(format!("json parse error: {error}")))?;
    json.get("id")
        .and_then(Value::as_i64)
        .and_then(|id| i32::try_from(id).ok())
        .ok_or_else(|| Error::Registry(format!("missing 'id' in: {text}")))
}
