use ravasta::{sign_webhook, verify_webhook, WebhookError};

const SECRET: &str = "whsec_testsecret0123456789";
const TS: i64 = 1_700_000_000;
const BODY: &[u8] = br#"{"id":"evt_1","type":"email.delivered"}"#;
const VECTOR: &str = "v1=e75940b1ca99f98bdf45ae27fa0662cbc4d2baa8f2ba081779190809f71ac549";

fn verify(sig: &str, ts: &str, body: &[u8], now: i64) -> Result<(), WebhookError> {
    verify_webhook(SECRET, ts, sig, body, Some(now))
}

#[test]
fn test_vector() {
    assert_eq!(sign_webhook(SECRET, TS, BODY), VECTOR);
}

#[test]
fn valid_signature_passes() {
    assert_eq!(verify(VECTOR, "1700000000", BODY, TS + 10), Ok(()));
}

#[test]
fn default_now_is_the_current_time() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let sig = sign_webhook(SECRET, now, BODY);
    assert_eq!(
        verify_webhook(SECRET, &now.to_string(), &sig, BODY, None),
        Ok(())
    );
    let old = sign_webhook(SECRET, TS, BODY);
    assert_eq!(
        verify_webhook(SECRET, "1700000000", &old, BODY, None),
        Err(WebhookError::Stale)
    );
}

#[test]
fn tampered_body_secret_or_signature_fails() {
    let bad = br#"{"id":"evt_1","type":"email.bounced"}"#;
    assert_eq!(
        verify(VECTOR, "1700000000", bad, TS),
        Err(WebhookError::Signature)
    );
    assert_eq!(
        verify_webhook("whsec_other", "1700000000", VECTOR, BODY, Some(TS)),
        Err(WebhookError::Signature)
    );
    let flipped = VECTOR.replace("e759", "e758");
    assert_eq!(
        verify(&flipped, "1700000000", BODY, TS),
        Err(WebhookError::Signature)
    );
    assert_eq!(
        verify("", "1700000000", BODY, TS),
        Err(WebhookError::Signature)
    );
    // The timestamp is part of the MAC.
    assert_eq!(
        verify(VECTOR, "1700000001", BODY, TS),
        Err(WebhookError::Signature)
    );
}

#[test]
fn non_integer_timestamp_fails() {
    assert_eq!(
        verify(VECTOR, "abc", BODY, TS),
        Err(WebhookError::Signature)
    );
    assert_eq!(verify(VECTOR, "", BODY, TS), Err(WebhookError::Signature));
}

#[test]
fn stale_and_future_timestamps_fail() {
    assert_eq!(
        verify(VECTOR, "1700000000", BODY, TS + 301),
        Err(WebhookError::Stale)
    );
    assert_eq!(
        verify(VECTOR, "1700000000", BODY, TS - 301),
        Err(WebhookError::Stale)
    );
    assert_eq!(verify(VECTOR, "1700000000", BODY, TS + 300), Ok(()));
    assert_eq!(verify(VECTOR, "1700000000", BODY, TS - 300), Ok(()));
}

#[test]
fn signature_mismatch_is_checked_before_staleness() {
    assert_eq!(
        verify("v1=00", "1700000000", BODY, TS + 10_000),
        Err(WebhookError::Signature)
    );
}

#[test]
fn rotation_accepts_any_listed_signature() {
    let header = format!("v1=deadbeef {VECTOR}");
    assert_eq!(verify(&header, "1700000000", BODY, TS), Ok(()));
    let header = format!("{VECTOR} v1=deadbeef");
    assert_eq!(verify(&header, "1700000000", BODY, TS), Ok(()));
    assert_eq!(
        verify("v1=aa v1=bb", "1700000000", BODY, TS),
        Err(WebhookError::Signature)
    );
}
