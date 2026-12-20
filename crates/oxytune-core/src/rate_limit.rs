//! Spotify Personal API rate-limit and quota helpers.
//!
//! The Personal Web API returns HTTP 429 for both short-lived rate limits and
//! developer-account quota exhaustion. A `reason` of `QUOTA_EXCEEDED` means the
//! affected endpoints must not be retried automatically; other 429 responses
//! are retried only after the server-provided `Retry-After` delay.

use std::{fmt, time::Duration};

use reqwest::header::HeaderMap;
use serde::Deserialize;

/// Maximum automatic retries after a non-quota HTTP 429.
pub(crate) const MAX_RATE_LIMIT_RETRIES: u32 = 3;
/// Delay used when a rate-limit response has no usable `Retry-After` header.
pub(crate) const DEFAULT_RETRY_AFTER_SECS: u64 = 1;
/// Upper bound for an automatic `Retry-After` wait.
pub(crate) const MAX_RETRY_AFTER_SECS: u64 = 120;

/// A parsed `Retry-After` value, in seconds.
///
/// `None` means the header was absent or was not a non-negative number of
/// seconds. The caller then uses the documented one-second fallback delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryAfter(pub Option<u64>);

impl RetryAfter {
    /// The server-provided value, if any.
    pub fn seconds(self) -> Option<u64> {
        self.0
    }

    /// The delay before the next automatic retry.
    pub(crate) fn delay(self) -> Duration {
        Duration::from_secs(
            self.0
                .unwrap_or(DEFAULT_RETRY_AFTER_SECS)
                .min(MAX_RETRY_AFTER_SECS),
        )
    }
}

impl fmt::Display for RetryAfter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(seconds) => write!(formatter, "{seconds} second(s)"),
            None => formatter.write_str("an unspecified number of seconds"),
        }
    }
}

pub(crate) fn from_headers(headers: &HeaderMap) -> RetryAfter {
    let value = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok());
    RetryAfter(value.and_then(parse_retry_after))
}

fn parse_retry_after(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let seconds = value.parse::<f64>().ok()?;
    if !seconds.is_finite() || seconds < 0.0 || seconds > u64::MAX as f64 {
        return None;
    }
    Some(seconds.ceil() as u64)
}

/// The subset of Spotify's error envelope that OxyTune uses for decisions.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedApiError {
    pub message: Option<String>,
    pub reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct ErrorEnvelope {
    error: Option<ErrorBody>,
    reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct ErrorBody {
    message: Option<String>,
    reason: Option<String>,
}

/// Parses the Personal API error schema: `{ "error": { "status", "message", "reason"? } }`.
///
/// A top-level `reason` is also accepted because OAuth token errors can have
/// a different envelope shape while still carrying the same quota marker.
pub(crate) fn parse_api_error(body: &str) -> ParsedApiError {
    let Ok(envelope) = serde_json::from_str::<ErrorEnvelope>(body) else {
        return ParsedApiError::default();
    };
    let error = envelope.error.unwrap_or_default();
    ParsedApiError {
        message: error.message,
        reason: error.reason.or(envelope.reason),
    }
}

pub(crate) fn is_quota_exceeded(error: &ParsedApiError) -> bool {
    error.reason.as_deref() == Some("QUOTA_EXCEEDED")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_parses_whole_and_fractional_non_negative_seconds() {
        assert_eq!(parse_retry_after("3"), Some(3));
        assert_eq!(parse_retry_after(" 0 "), Some(0));
        assert_eq!(parse_retry_after("0.2"), Some(1));
        assert_eq!(parse_retry_after("-1"), None);
        assert_eq!(parse_retry_after("soon"), None);
        assert_eq!(parse_retry_after(""), None);
        assert_eq!(parse_retry_after("NaN"), None);
    }

    #[test]
    fn missing_retry_after_uses_the_documented_one_second_fallback() {
        assert_eq!(
            RetryAfter(None).delay(),
            Duration::from_secs(DEFAULT_RETRY_AFTER_SECS)
        );
        assert_eq!(RetryAfter(Some(0)).delay(), Duration::ZERO);
        assert_eq!(RetryAfter(Some(7)).delay(), Duration::from_secs(7));
        assert_eq!(
            RetryAfter(Some(10_000)).delay(),
            Duration::from_secs(MAX_RETRY_AFTER_SECS)
        );
    }

    #[test]
    fn error_envelope_distinguishes_quota_from_a_plain_rate_limit() {
        let quota = parse_api_error(
            r#"{"error":{"status":429,"message":"Too many requests","reason":"QUOTA_EXCEEDED"}}"#,
        );
        assert_eq!(quota.message.as_deref(), Some("Too many requests"));
        assert!(is_quota_exceeded(&quota));

        let rate_limit =
            parse_api_error(r#"{"error":{"status":429,"message":"Too many requests"}}"#);
        assert!(!is_quota_exceeded(&rate_limit));

        let top_level_reason = parse_api_error(r#"{"reason":"QUOTA_EXCEEDED"}"#);
        assert!(is_quota_exceeded(&top_level_reason));

        assert_eq!(parse_api_error("not json"), ParsedApiError::default());
    }
}
