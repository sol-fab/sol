//! A bounded, jittered, non-blocking operation retry.
//!
//! Sol retries the *operation* that failed transiently — the dependency call
//! inside the handler — never the message or the handler as a whole. The four
//! policy fields are the same vocabulary OCaml's `sol-retry` and TypeScript's
//! `@sol-fab/retry` use.

use std::future::Future;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub base_delay_s: f64,
    pub max_delay_s: f64,
    /// Total attempts, not retries. Negative means unbounded; zero is refused.
    pub max_attempts: i32,
    pub jitter_ratio: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            base_delay_s: 1.0,
            max_delay_s: 600.0,
            max_attempts: 5,
            jitter_ratio: 0.1,
        }
    }
}

impl Policy {
    /// Validate the policy. `Err` states which field is unusable.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_attempts == 0 {
            return Err("max_attempts must be nonzero (negative = unlimited)".to_string());
        }
        let non_negative = |name: &str, value: f64| {
            if value.is_finite() && value >= 0.0 {
                Ok(())
            } else {
                Err(format!("{name} must be a finite number >= 0 (got {value})"))
            }
        };
        non_negative("base_delay_s", self.base_delay_s)?;
        non_negative("max_delay_s", self.max_delay_s)?;
        if !(self.jitter_ratio.is_finite() && (0.0..=1.0).contains(&self.jitter_ratio)) {
            return Err(format!(
                "jitter_ratio must be a finite number within [0, 1] (got {})",
                self.jitter_ratio
            ));
        }
        Ok(())
    }

    /// The delay before attempt `n + 1`, given `attempt` is the attempt that
    /// just failed (1-based). The raw delay doubles per attempt and is capped;
    /// jitter spreads it by up to `jitter_ratio` either side.
    pub fn backoff_s(&self, attempt: u32) -> f64 {
        let raw = self.base_delay_s * 2f64.powi(attempt.saturating_sub(1) as i32);
        let jittered = if self.jitter_ratio <= 0.0 {
            raw
        } else {
            let unit = rand::random::<f64>() * (2.0 * self.jitter_ratio);
            raw * (1.0 + (unit - self.jitter_ratio))
        };
        jittered.clamp(0.0, self.max_delay_s)
    }
}

/// A validated retry policy.
#[derive(Clone, Debug, PartialEq)]
pub struct Retry {
    policy: Policy,
}

impl Retry {
    pub fn new(policy: Policy) -> Result<Self, String> {
        policy.validate()?;
        Ok(Self { policy })
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Run `operation` until it succeeds, the attempt budget is exhausted, or
    /// the future is cancelled. Exhaustion returns the final error unchanged;
    /// the caller decides what it means.
    pub async fn run<T, E, F, Fut>(&self, mut operation: F) -> Result<T, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let mut attempt: u32 = 1;
        loop {
            match operation().await {
                Ok(value) => return Ok(value),
                Err(error) => {
                    if self.policy.max_attempts > 0 && attempt as i32 >= self.policy.max_attempts {
                        return Err(error);
                    }
                    let delay = Duration::from_secs_f64(self.policy.backoff_s(attempt));
                    tokio::time::sleep(delay).await;
                    attempt = attempt.saturating_add(1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn zero_attempts_is_refused() {
        let policy = Policy {
            max_attempts: 0,
            ..Policy::default()
        };
        assert!(policy.validate().is_err());
    }

    #[test]
    fn negative_attempts_is_unlimited() {
        let policy = Policy {
            max_attempts: -1,
            ..Policy::default()
        };
        assert!(policy.validate().is_ok());
    }

    #[tokio::test]
    async fn exhaustion_returns_the_last_error() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let seen = attempts.clone();
        let retry = Retry::new(Policy {
            base_delay_s: 0.0,
            max_delay_s: 0.0,
            max_attempts: 3,
            jitter_ratio: 0.0,
        })
        .unwrap();
        let result: Result<(), usize> = retry
            .run(|| {
                let count = seen.fetch_add(1, Ordering::SeqCst) + 1;
                async move { Err(count) }
            })
            .await;
        assert_eq!(result, Err(3));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_success_stops_retrying() {
        let retry = Retry::new(Policy {
            base_delay_s: 0.0,
            max_delay_s: 0.0,
            max_attempts: 5,
            jitter_ratio: 0.0,
        })
        .unwrap();
        let mut calls = 0;
        let result: Result<u8, ()> = retry
            .run(|| {
                calls += 1;
                async move {
                    if calls >= 2 {
                        Ok(calls)
                    } else {
                        Err(())
                    }
                }
            })
            .await;
        assert_eq!(result, Ok(2));
    }
}
