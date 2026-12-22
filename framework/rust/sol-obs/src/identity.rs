use crate::setting;

/// The Sol semantic-identity variables, in the order the platform renders
/// them. The variable names are the contract; an absent value contributes no
/// label (`SOL_ENV` is absent when no target is resolved).
pub const TAXONOMY: [(&str, &str); 6] = [
    ("SOL_WORKSPACE", "workspace"),
    ("SOL_ENV", "env"),
    ("SOL_DOMAIN", "domain"),
    ("SOL_SERVICE", "service"),
    ("SOL_PRIMITIVE", "primitive"),
    ("SOL_RELEASE", "release"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkloadIdentity {
    pub fields: Vec<(String, String)>,
}

impl WorkloadIdentity {
    /// Read the identity the deployment injected into this process.
    pub fn from_env() -> Self {
        let mut fields = Vec::new();
        for (variable, label) in TAXONOMY {
            if let Some(value) = setting(variable) {
                fields.push((label.to_string(), value));
            }
        }
        Self { fields }
    }

    pub fn get(&self, label: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(key, _)| key == label)
            .map(|(_, value)| value.as_str())
    }

    pub fn service(&self, fallback: &str) -> String {
        self.get("service")
            .map(str::to_string)
            .unwrap_or_else(|| fallback.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_six_identity_variables() {
        let values = [
            ("SOL_WORKSPACE", "pluto"),
            ("SOL_ENV", "production"),
            ("SOL_DOMAIN", "payments"),
            ("SOL_SERVICE", "charge-svc"),
            ("SOL_PRIMITIVE", "svc"),
            ("SOL_RELEASE", "r-0123456789abcdef"),
        ];
        for (key, value) in values {
            std::env::set_var(key, value);
        }
        for (key, _) in TAXONOMY {
            std::env::remove_var(key);
        }
        for (key, value) in values {
            std::env::set_var(key, value);
        }
        let identity = WorkloadIdentity::from_env();
        assert_eq!(identity.get("workspace"), Some("pluto"));
        assert_eq!(identity.get("env"), Some("production"));
        assert_eq!(identity.get("domain"), Some("payments"));
        assert_eq!(identity.get("service"), Some("charge-svc"));
        assert_eq!(identity.get("primitive"), Some("svc"));
        assert_eq!(identity.get("release"), Some("r-0123456789abcdef"));
    }
}
