use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;

const JWKS_TTL: Duration = Duration::from_secs(300);
const REFRESH_AFTER_MISS: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadIdentityConfig {
    /// The callee's own unit (`SOL_UNIT`), which is also the required audience.
    pub audience: String,
    /// `"<namespace>:<serviceaccount>" -> caller unit`.
    pub callers: HashMap<String, String>,
    pub trusted_issuer: String,
}

impl WorkloadIdentityConfig {
    pub fn from_env() -> Result<Self, String> {
        let audience = setting("SOL_UNIT")
            .ok_or_else(|| "SOL_UNIT is not set: the workload has no audience".to_string())?;
        let trusted_issuer = setting("SOL_TRUSTED_WORKLOAD_ISSUER").ok_or_else(|| {
            "SOL_TRUSTED_WORKLOAD_ISSUER is not set: the target projected no trust root".to_string()
        })?;
        let callers = callers_of_projection(&setting("SOL_CALLED_BY").unwrap_or_default());
        Ok(Self {
            audience,
            callers,
            trusted_issuer,
        })
    }
}

/// Parse `SOL_CALLED_BY`: `unit=namespace:serviceaccount` entries, comma
/// separated. Malformed entries are ignored, exactly as the OCaml adapter
/// treats its projection.
pub fn callers_of_projection(raw: &str) -> HashMap<String, String> {
    raw.split(',')
        .filter_map(|entry| {
            let (unit, service_account) = entry.split_once('=')?;
            let unit = unit.trim();
            let service_account = service_account.trim();
            if unit.is_empty() || service_account.is_empty() {
                None
            } else {
                Some((service_account.to_string(), unit.to_string()))
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Public,
    Unit {
        unit: String,
        service_account: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthFailure {
    Unauthorized(String),
    Forbidden(String),
    ServerError(String),
}

struct CachedKey {
    kid: Option<String>,
    alg: Algorithm,
    key: DecodingKey,
}

struct CachedJwks {
    fetched_at: Instant,
    keys: Vec<CachedKey>,
}

pub struct WorkloadAuthenticator {
    config: Option<WorkloadIdentityConfig>,
    cache: Mutex<Option<CachedJwks>>,
    http: reqwest::Client,
}

impl WorkloadAuthenticator {
    pub fn from_env() -> Self {
        let config = match (setting("SOL_UNIT"), setting("SOL_TRUSTED_WORKLOAD_ISSUER")) {
            (Some(audience), Some(trusted_issuer)) => Some(WorkloadIdentityConfig {
                audience,
                callers: callers_of_projection(&setting("SOL_CALLED_BY").unwrap_or_default()),
                trusted_issuer,
            }),
            _ => None,
        };
        Self {
            config,
            cache: Mutex::new(None),
            http: reqwest::Client::new(),
        }
    }

    pub fn with_config(config: WorkloadIdentityConfig) -> Self {
        Self {
            config: Some(config),
            cache: Mutex::new(None),
            http: reqwest::Client::new(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.config.is_some()
    }

    /// Authenticate a Sol-to-Sol request. Routes require this by default.
    pub async fn authorize(&self, authorization: Option<&str>) -> Result<Principal, AuthFailure> {
        let config = self.config.as_ref().ok_or_else(|| {
            AuthFailure::ServerError(
                "workload identity is not projected: SOL_UNIT or \
                 SOL_TRUSTED_WORKLOAD_ISSUER is missing"
                    .to_string(),
            )
        })?;
        let token = bearer_token(authorization)?;
        let header = decode_header(token)
            .map_err(|_| AuthFailure::Unauthorized("Malformed JWT".to_string()))?;
        if !matches!(
            header.alg,
            Algorithm::RS256 | Algorithm::ES256 | Algorithm::ES384
        ) {
            return Err(AuthFailure::Unauthorized(
                "JWT alg not permitted".to_string(),
            ));
        }
        let payload = insecure_payload(token)?;
        let issuer = payload
            .get("iss")
            .and_then(Value::as_str)
            .ok_or_else(|| AuthFailure::Unauthorized("JWT issuer missing".to_string()))?;
        if issuer != config.trusted_issuer {
            return Err(AuthFailure::Unauthorized(format!(
                "JWT issuer is not trusted: {issuer}"
            )));
        }
        let keys = self.keys(config, false).await?;
        let candidates: Vec<&CachedKey> = keys
            .iter()
            .filter(|key| key.alg == header.alg)
            .filter(|key| match (&header.kid, &key.kid) {
                (Some(expected), Some(actual)) => expected == actual,
                (Some(_), None) => false,
                (None, _) => true,
            })
            .collect();
        let keys = if candidates.is_empty() {
            self.keys(config, true).await?
        } else {
            keys
        };
        for key in keys
            .iter()
            .filter(|key| key.alg == header.alg)
            .filter(|key| match (&header.kid, &key.kid) {
                (Some(expected), Some(actual)) => expected == actual,
                (Some(_), None) => false,
                (None, _) => true,
            })
        {
            let mut validation = Validation::new(header.alg);
            validation.leeway = 0;
            validation.validate_exp = false;
            validation.validate_nbf = false;
            validation.required_spec_claims = HashSet::new();
            validation.set_audience(&[config.audience.as_str()]);
            validation.set_issuer(&[config.trusted_issuer.as_str()]);
            if let Ok(data) = decode::<Value>(token, &key.key, &validation) {
                check_time_claims(&data.claims)?;
                let subject = data
                    .claims
                    .get("sub")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AuthFailure::Unauthorized("JWT subject missing".to_string()))?;
                let service_account =
                    subject
                        .strip_prefix("system:serviceaccount:")
                        .ok_or_else(|| {
                            AuthFailure::Forbidden(
                                "JWT subject is not a Sol workload identity".to_string(),
                            )
                        })?;
                let (namespace, name) = service_account.split_once(':').ok_or_else(|| {
                    AuthFailure::Forbidden("JWT subject is not a Sol workload identity".to_string())
                })?;
                let key = format!("{namespace}:{name}");
                return match config.callers.get(&key) {
                    Some(unit) => Ok(Principal::Unit {
                        unit: unit.clone(),
                        service_account: key,
                    }),
                    None => Err(AuthFailure::Forbidden(format!(
                        "caller {key} is not declared for this unit"
                    ))),
                };
            }
        }
        Err(AuthFailure::Unauthorized(
            "JWT signature did not verify against the trusted issuer".to_string(),
        ))
    }

    async fn keys(
        &self,
        config: &WorkloadIdentityConfig,
        force_refresh: bool,
    ) -> Result<Vec<CachedKey>, AuthFailure> {
        let mut cache = self.cache.lock().await;
        let fresh = match cache.as_ref() {
            Some(cached) if !force_refresh && cached.fetched_at.elapsed() < JWKS_TTL => {
                Some(cached.fetched_at)
            }
            Some(cached) if force_refresh && cached.fetched_at.elapsed() < REFRESH_AFTER_MISS => {
                Some(cached.fetched_at)
            }
            _ => None,
        };
        if fresh.is_some() {
            return Ok(clone_keys(cache.as_ref().expect("cache present")));
        }
        let refreshed = self.refresh(config).await?;
        let keys = clone_keys(&refreshed);
        *cache = Some(refreshed);
        Ok(keys)
    }

    async fn refresh(&self, config: &WorkloadIdentityConfig) -> Result<CachedJwks, AuthFailure> {
        let issuer = config.trusted_issuer.trim_end_matches('/');
        let issuer_url = Url::parse(issuer)
            .map_err(|error| AuthFailure::ServerError(format!("bad trusted issuer: {error}")))?;
        if issuer_url.scheme() != "https" {
            return Err(AuthFailure::ServerError(
                "the trusted issuer must be https://".to_string(),
            ));
        }
        let discovery_url = format!("{issuer}/.well-known/openid-configuration");
        let discovery: Discovery = get_json(&self.http, &discovery_url).await?;
        if discovery.issuer != config.trusted_issuer {
            return Err(AuthFailure::ServerError(format!(
                "discovery issuer {:?} does not equal the trusted issuer {:?}",
                discovery.issuer, config.trusted_issuer
            )));
        }
        let jwks_url = Url::parse(&discovery.jwks_uri)
            .map_err(|error| AuthFailure::ServerError(format!("bad jwks_uri: {error}")))?;
        if jwks_url.scheme() != "https" || jwks_url.origin() != issuer_url.origin() {
            return Err(AuthFailure::ServerError(
                "jwks_uri must use the trusted issuer's HTTPS origin".to_string(),
            ));
        }
        let set: JwkSet = get_json(&self.http, discovery.jwks_uri.as_str()).await?;
        let keys = set.keys.iter().filter_map(parse_key).collect::<Vec<_>>();
        if keys.is_empty() {
            return Err(AuthFailure::ServerError(
                "the trusted issuer returned no usable signing key".to_string(),
            ));
        }
        Ok(CachedJwks {
            fetched_at: Instant::now(),
            keys,
        })
    }
}

fn clone_keys(cache: &CachedJwks) -> Vec<CachedKey> {
    cache
        .keys
        .iter()
        .map(|key| CachedKey {
            kid: key.kid.clone(),
            alg: key.alg,
            key: key.key.clone(),
        })
        .collect()
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct JwkSet {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: Option<String>,
    kid: Option<String>,
    alg: Option<String>,
    n: Option<String>,
    e: Option<String>,
    x: Option<String>,
    y: Option<String>,
    crv: Option<String>,
}

fn parse_key(jwk: &Jwk) -> Option<CachedKey> {
    let kind = jwk.kty.as_deref()?;
    let alg = match jwk.alg.as_deref() {
        Some("RS256") => Algorithm::RS256,
        Some("ES256") => Algorithm::ES256,
        Some("ES384") => Algorithm::ES384,
        Some(_) => return None,
        None => match kind {
            "RSA" => Algorithm::RS256,
            "EC" => match jwk.crv.as_deref() {
                Some("P-256") => Algorithm::ES256,
                Some("P-384") => Algorithm::ES384,
                _ => return None,
            },
            _ => return None,
        },
    };
    let key = match kind {
        "RSA" => DecodingKey::from_rsa_components(jwk.n.as_deref()?, jwk.e.as_deref()?).ok()?,
        "EC" => DecodingKey::from_ec_components(jwk.x.as_deref()?, jwk.y.as_deref()?).ok()?,
        _ => return None,
    };
    Some(CachedKey {
        kid: jwk.kid.clone(),
        alg,
        key,
    })
}

async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> Result<T, AuthFailure> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| AuthFailure::ServerError(format!("issuer fetch failed: {error}")))?;
    if !response.status().is_success() {
        return Err(AuthFailure::ServerError(format!(
            "issuer fetch {url} returned HTTP {}",
            response.status().as_u16()
        )));
    }
    response.json::<T>().await.map_err(|error| {
        AuthFailure::ServerError(format!("issuer response was not usable: {error}"))
    })
}

fn check_time_claims(claims: &Value) -> Result<(), AuthFailure> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    let numeric = |name: &str| -> Result<Option<f64>, AuthFailure> {
        match claims.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_f64().map(Some).ok_or_else(|| {
                AuthFailure::Unauthorized(format!("JWT {name} is not a numeric date"))
            }),
        }
    };
    if let Some(exp) = numeric("exp")? {
        if exp < now {
            return Err(AuthFailure::Unauthorized("JWT has expired".to_string()));
        }
    }
    if let Some(nbf) = numeric("nbf")? {
        if nbf > now {
            return Err(AuthFailure::Unauthorized(
                "JWT is not valid yet".to_string(),
            ));
        }
    }
    Ok(())
}

fn bearer_token(authorization: Option<&str>) -> Result<&str, AuthFailure> {
    let value = authorization
        .ok_or_else(|| AuthFailure::Unauthorized("Missing Authorization header".to_string()))?;
    value.strip_prefix("Bearer ").ok_or_else(|| {
        AuthFailure::Unauthorized("Authorization header must be 'Bearer <token>'".to_string())
    })
}

fn insecure_payload(token: &str) -> Result<Value, AuthFailure> {
    let mut parts = token.split('.');
    let _header = parts.next();
    let payload = parts
        .next()
        .ok_or_else(|| AuthFailure::Unauthorized("Malformed JWT".to_string()))?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| AuthFailure::Unauthorized("Malformed JWT".to_string()))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| AuthFailure::Unauthorized("Malformed JWT".to_string()))?;
    if !value.is_object() {
        return Err(AuthFailure::Unauthorized(
            "Malformed JWT: payload is not a JSON object".to_string(),
        ));
    }
    Ok(value)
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
    fn parses_the_called_by_projection() {
        let callers = callers_of_projection("orders/checkout_svc=sol-orders:checkout-svc, bad=,x=");
        assert_eq!(
            callers.get("sol-orders:checkout-svc").map(String::as_str),
            Some("orders/checkout_svc")
        );
        assert_eq!(callers.len(), 1);
    }

    #[test]
    fn a_missing_or_non_bearer_header_is_unauthorized() {
        assert!(matches!(
            bearer_token(None),
            Err(AuthFailure::Unauthorized(_))
        ));
        assert!(matches!(
            bearer_token(Some("Basic abc")),
            Err(AuthFailure::Unauthorized(_))
        ));
        assert_eq!(bearer_token(Some("Bearer abc")), Ok("abc"));
    }
}
