//! Sending a request again when it failed in a way that may pass: a
//! connection that dropped, a server that errored, or a rate limit.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::run::{Response, TransportError};

/// The most times a request is sent again.
pub const MAX_RETRIES: u8 = 10;

/// The longest the transport waits before sending again, whatever the delay
/// or the server's `Retry-After` asks for.
pub const MAX_WAIT: Duration = Duration::from_secs(60);

/// How a request is sent again, as saved with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retry {
    /// Times to send again after the first attempt, at most [`MAX_RETRIES`].
    pub count: u8,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub backoff: Backoff,
    #[serde(default)]
    pub on: RetryOn,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backoff {
    /// Every wait is the delay.
    #[default]
    Fixed,
    /// The delay doubles after each attempt.
    Exponential,
}

/// What counts as a failure worth another attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetryOn {
    /// No response: refused, reset, timed out.
    pub network: bool,
    pub status_5xx: bool,
    pub status_429: bool,
}

impl Default for RetryOn {
    fn default() -> Self {
        Self {
            network: true,
            status_5xx: true,
            status_429: true,
        }
    }
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            count: 2,
            delay_ms: 500,
            backoff: Backoff::Exponential,
            on: RetryOn::default(),
        }
    }
}

impl Retry {
    /// This setting with every value inside its limit, as files from other
    /// hands may hold anything.
    #[must_use]
    pub fn limited(self) -> Self {
        let longest = u64::try_from(MAX_WAIT.as_millis()).unwrap_or(u64::MAX);
        Self {
            count: self.count.min(MAX_RETRIES),
            delay_ms: self.delay_ms.min(longest),
            ..self
        }
    }

    /// Whether `outcome` is a failure this setting sends again.
    pub fn wants(&self, outcome: &Result<Response, TransportError>) -> bool {
        match outcome {
            Err(error) => self.on.network && error.retryable,
            Ok(response) => {
                (self.on.status_5xx && (500..600).contains(&response.status))
                    || (self.on.status_429 && response.status == 429)
            }
        }
    }

    /// How long to wait before attempt `made + 1`, or `None` when `outcome`,
    /// the result of attempt number `made` (the first is 1), is final.
    pub fn next_wait(
        &self,
        made: u32,
        outcome: &Result<Response, TransportError>,
    ) -> Option<Duration> {
        let limited = self.limited();
        if made > u32::from(limited.count) || !limited.wants(outcome) {
            return None;
        }
        let asked = outcome.as_ref().ok().and_then(retry_after);
        Some(
            asked
                .unwrap_or_else(|| limited.backoff_wait(made))
                .min(MAX_WAIT),
        )
    }

    fn backoff_wait(&self, made: u32) -> Duration {
        let base = Duration::from_millis(self.delay_ms);
        match self.backoff {
            Backoff::Fixed => base,
            Backoff::Exponential => base.saturating_mul(1_u32 << made.saturating_sub(1).min(16)),
        }
    }
}

/// The seconds a `Retry-After` header asks to wait. Only the delay-seconds
/// form is read; an HTTP date is ignored, so the setting's own delay applies.
fn retry_after(response: &Response) -> Option<Duration> {
    let seconds = response
        .headers
        .get("retry-after")?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::headers::Headers;
    use crate::run::BodySize;

    fn reply(status: u16, headers: &[(&str, &str)]) -> Result<Response, TransportError> {
        Ok(Response {
            status,
            reason: String::new(),
            headers: headers.iter().copied().collect::<Headers>(),
            body: Vec::new(),
            truncated: false,
            size: BodySize::default(),
            redirects: Vec::new(),
            sent: None,
            attempts: 1,
            timings: None,
            grpc: None,
        })
    }

    fn setting(count: u8, delay_ms: u64, backoff: Backoff) -> Retry {
        Retry {
            count,
            delay_ms,
            backoff,
            on: RetryOn::default(),
        }
    }

    #[test]
    fn server_errors_and_rate_limits_are_retried_other_statuses_are_not() {
        let retry = setting(3, 100, Backoff::Fixed);
        assert!(retry.wants(&reply(503, &[])));
        assert!(retry.wants(&reply(429, &[])));
        assert!(!retry.wants(&reply(200, &[])));
        assert!(!retry.wants(&reply(404, &[])));
        assert!(!retry.wants(&reply(600, &[])));
    }

    #[test]
    fn each_trigger_can_be_switched_off() {
        let mut retry = setting(3, 100, Backoff::Fixed);
        retry.on = RetryOn {
            network: false,
            status_5xx: false,
            status_429: true,
        };
        assert!(!retry.wants(&reply(500, &[])));
        assert!(retry.wants(&reply(429, &[])));
        assert!(!retry.wants(&Err(TransportError::retryable("refused"))));
    }

    #[test]
    fn only_a_retryable_failure_without_a_response_is_sent_again() {
        let retry = setting(3, 100, Backoff::Fixed);
        assert!(retry.wants(&Err(TransportError::retryable("reset"))));
        assert!(!retry.wants(&Err(TransportError::new("Invalid header: x"))));
    }

    #[test]
    fn a_fixed_backoff_waits_the_delay_and_an_exponential_one_doubles_it() {
        let fixed = setting(5, 100, Backoff::Fixed);
        let doubling = setting(5, 100, Backoff::Exponential);
        let failed = reply(500, &[]);
        let waits = |retry: Retry| -> Vec<u128> {
            (1..=5)
                .map(|made| retry.next_wait(made, &failed).unwrap().as_millis())
                .collect()
        };
        assert_eq!(waits(fixed), [100; 5]);
        assert_eq!(waits(doubling), [100, 200, 400, 800, 1600]);
    }

    #[test]
    fn no_attempt_follows_the_last_one() {
        let retry = setting(2, 0, Backoff::Fixed);
        let failed = reply(500, &[]);
        assert!(retry.next_wait(2, &failed).is_some());
        assert_eq!(retry.next_wait(3, &failed), None);
        assert_eq!(setting(0, 0, Backoff::Fixed).next_wait(1, &failed), None);
    }

    #[test]
    fn a_success_ends_the_retries() {
        assert_eq!(
            setting(3, 0, Backoff::Fixed).next_wait(1, &reply(200, &[])),
            None
        );
    }

    #[test]
    fn retry_after_replaces_the_delay_up_to_a_minute() {
        let retry = setting(3, 100, Backoff::Fixed);
        assert_eq!(
            retry.next_wait(1, &reply(429, &[("Retry-After", "2")])),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            retry.next_wait(1, &reply(503, &[("retry-after", "3600")])),
            Some(MAX_WAIT)
        );
        assert_eq!(
            retry.next_wait(
                1,
                &reply(503, &[("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT")])
            ),
            Some(Duration::from_millis(100))
        );
    }

    #[test]
    fn values_beyond_the_limits_are_cut_down() {
        let wild = Retry {
            count: 200,
            delay_ms: u64::MAX,
            backoff: Backoff::Exponential,
            on: RetryOn::default(),
        };
        let limited = wild.limited();
        assert_eq!(limited.count, MAX_RETRIES);
        let failed = reply(500, &[]);
        assert_eq!(wild.next_wait(1, &failed), Some(MAX_WAIT));
        assert_eq!(wild.next_wait(11, &failed), None);
        assert_eq!(wild.next_wait(u32::MAX, &failed), None);
    }

    #[test]
    fn a_file_may_leave_everything_but_the_count_out() {
        let retry: Retry = serde_json::from_str(r#"{"count":3}"#).unwrap();
        assert_eq!(
            retry,
            Retry {
                count: 3,
                delay_ms: 0,
                backoff: Backoff::Fixed,
                on: RetryOn::default(),
            }
        );
        let partial: Retry = serde_json::from_str(r#"{"count":1,"on":{"network":false}}"#).unwrap();
        assert!(!partial.on.network && partial.on.status_5xx && partial.on.status_429);
    }
}
