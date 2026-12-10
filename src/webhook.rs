use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Header names of a webhook delivery.
pub const HEADER_WEBHOOK_ID: &str = "Webhook-Id";
pub const HEADER_WEBHOOK_TIMESTAMP: &str = "Webhook-Timestamp";
pub const HEADER_WEBHOOK_SIGNATURE: &str = "Webhook-Signature";

/// How far a timestamp may be from now, either way, in seconds.
pub const WEBHOOK_TOLERANCE_SECS: i64 = 300;

/// Why a delivery was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookError {
    /// The signature does not match (or the timestamp is not an integer).
    Signature,
    /// The timestamp is outside the replay window.
    Stale,
}

impl fmt::Display for WebhookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WebhookError::Signature => f.write_str("ravasta: webhook signature does not match"),
            WebhookError::Stale => {
                f.write_str("ravasta: webhook timestamp is outside the replay window")
            }
        }
    }
}

impl std::error::Error for WebhookError {}

/// Returns the `Webhook-Signature` value (`v1=<hex>`) for a body. The MAC
/// covers `<unix seconds>.<raw body>`; the secret is used as is, including
/// its `whsec_` prefix. Exposed mainly so tests can sign deliveries.
pub fn sign_webhook(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("v1={}", hex::encode(mac.finalize().into_bytes()))
}

/// Checks a delivery. Pass the RAW request body (re-encoded JSON will not
/// match) and the `Webhook-Timestamp` and `Webhook-Signature` header values.
/// The signature header may list several space-separated signatures while a
/// secret is rotated; one match is enough. `now` is Unix seconds; `None`
/// uses the current time.
pub fn verify_webhook(
    secret: &str,
    timestamp_header: &str,
    signature_header: &str,
    body: &[u8],
    now: Option<i64>,
) -> Result<(), WebhookError> {
    let ts: i64 = timestamp_header
        .trim()
        .parse()
        .map_err(|_| WebhookError::Signature)?;
    let expected = sign_webhook(secret, ts, body);
    // No early exit: the work does not depend on which candidate matched.
    let mut matched = 0u8;
    for candidate in signature_header.split_whitespace() {
        matched |= candidate.as_bytes().ct_eq(expected.as_bytes()).unwrap_u8();
    }
    if matched == 0 {
        return Err(WebhookError::Signature);
    }
    let now = now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    });
    if (now - ts).abs() > WEBHOOK_TOLERANCE_SECS {
        return Err(WebhookError::Stale);
    }
    Ok(())
}
