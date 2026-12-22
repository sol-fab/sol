use sol_obs::TraceContext;

/// A declared synchronous peer call. The URL and projected-token variables are
/// derived from the callee's service name, not configured by the app.
#[derive(Clone, Debug)]
pub struct Peer {
    service: String,
}

impl Peer {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    pub fn url_env_var(&self) -> String {
        let mut name = String::new();
        for character in self.service.chars() {
            if character.is_ascii_lowercase() {
                name.push(character.to_ascii_uppercase());
            } else if character.is_ascii_uppercase()
                || character.is_ascii_digit()
                || character == '_'
            {
                name.push(character);
            } else {
                name.push('_');
            }
        }
        format!("{name}_URL")
    }

    pub fn token_file_env_var(&self) -> String {
        let url = self.url_env_var();
        format!("{}_TOKEN_FILE", url.trim_end_matches("_URL"))
    }

    pub fn url(&self) -> Result<String, String> {
        let name = self.url_env_var();
        let value = std::env::var(&name).map_err(|_| format!("{name} is not set"))?;
        let url = reqwest::Url::parse(value.trim())
            .map_err(|_| format!("{name} must be an absolute http(s) URL"))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(format!("{name} must be an absolute http(s) URL"));
        }
        Ok(url.to_string())
    }

    /// Build the caller headers: the projected ServiceAccount token when the
    /// declaration provided one, otherwise the explicit local-development
    /// plaintext opt-in. A missing projection is an error, never a downgrade.
    pub fn headers(&self, trace: Option<&TraceContext>) -> Result<Vec<(String, String)>, String> {
        let token_file = self.token_file_env_var();
        let mut headers = vec![];
        match std::env::var(&token_file)
            .ok()
            .filter(|v| !v.trim().is_empty())
        {
            Some(path) => {
                let token = std::fs::read_to_string(path.trim())
                    .map_err(|error| format!("could not read {token_file} ({path}): {error}"))?;
                let token = token.trim();
                if token.is_empty() {
                    return Err(format!("projected identity token file is empty: {path}"));
                }
                headers.push(("authorization".to_string(), format!("Bearer {token}")));
            }
            None => {
                let plaintext_opt_in = std::env::var("SOL_ALLOW_PLAINTEXT_PEER_AUTH")
                    .map(|value| value.trim() == "1")
                    .unwrap_or(false);
                if !plaintext_opt_in {
                    return Err(format!(
                        "{token_file} is not set, so this unit has no projected identity for \
                         {}; set SOL_ALLOW_PLAINTEXT_PEER_AUTH=1 only for local development \
                         to use SOL_API_KEY instead",
                        self.service
                    ));
                }
                let key = match (
                    std::env::var("SOL_API_KEY_FILE")
                        .ok()
                        .filter(|v| !v.trim().is_empty()),
                    std::env::var("SOL_API_KEY")
                        .ok()
                        .filter(|v| !v.trim().is_empty()),
                ) {
                    (Some(path), _) => std::fs::read_to_string(path.trim())
                        .map_err(|error| {
                            format!("could not read SOL_API_KEY_FILE {path}: {error}")
                        })?
                        .trim()
                        .to_string(),
                    (None, Some(key)) => key.trim().to_string(),
                    (None, None) => {
                        return Err("SOL_API_KEY/SOL_API_KEY_FILE is not set".to_string())
                    }
                };
                if key.is_empty() {
                    return Err("API key is empty".to_string());
                }
                headers.push(("x-api-key".to_string(), key));
            }
        }
        if let Some(context) = trace {
            sol_obs::inject_traceparent(&mut headers, context);
        }
        Ok(headers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_the_projected_variable_names() {
        let peer = Peer::new("checkout_svc");
        assert_eq!(peer.url_env_var(), "CHECKOUT_SVC_URL");
        assert_eq!(peer.token_file_env_var(), "CHECKOUT_SVC_TOKEN_FILE");
    }
}
