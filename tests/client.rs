mod common;

use std::time::Duration;

use common::*;
use ravasta::{Client, Error, ErrorKind};

fn api(e: Error) -> ravasta::ApiError {
    match e {
        Error::Api(a) => a,
        other => panic!("expected an API error, got {other:?}"),
    }
}

#[test]
fn success_sends_headers_and_body() {
    let m = Mock::new(vec![reply_h(
        202,
        &[("Idempotent-Replayed", "true")],
        RECEIPT,
    )]);
    let (c, _) = m.client();
    let r = c.emails().send(&send_req()).unwrap();
    assert_eq!(r.id, "em_1");
    assert!(r.replayed);
    let req = &m.reqs()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.target, "/v1/emails");
    assert_eq!(
        req.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(req.header("user-agent"), Some("ravasta-rust/0.1.0"));
    assert_eq!(req.header("accept"), Some("application/json"));
    assert_eq!(req.header("content-type"), Some("application/json"));
    let body = req.json();
    assert_eq!(body["subject"], "Hi");
    assert_eq!(body["to"][0], "b@example.org");
    assert!(body.get("template_id").is_none() && body.get("html").is_none());
}

#[test]
fn get_has_no_content_type() {
    let m = Mock::new(vec![reply(200, r#"{"data":{"id":"em_1"}}"#)]);
    let (c, _) = m.client();
    c.emails().get("em_1").unwrap();
    let req = &m.reqs()[0];
    assert_eq!(req.method, "GET");
    assert!(req.header("content-type").is_none());
    assert!(req.header("idempotency-key").is_none());
}

#[test]
fn each_error_class() {
    let cases = [
        (400, ErrorKind::BadRequest),
        (401, ErrorKind::Authentication),
        (403, ErrorKind::PermissionDenied),
        (404, ErrorKind::NotFound),
        (409, ErrorKind::Conflict),
        (422, ErrorKind::Validation),
        (503, ErrorKind::Server),
        (418, ErrorKind::Other),
    ];
    for (status, kind) in cases {
        let m = Mock::new(vec![api_err(status, "some_code", "boom")]);
        let c = Client::builder(KEY)
            .base_url(&m.base_url)
            .max_retries(0)
            .build();
        let e = api(c.emails().get("x").unwrap_err());
        assert_eq!(e.status, status);
        assert_eq!(e.kind(), kind, "status {status}");
        assert_eq!(e.code, "some_code");
        assert_eq!(e.request_id.as_deref(), Some("req_1"));
    }
    let m = Mock::new(vec![api_err(404, "not_found", "x")]);
    let (c, _) = m.client();
    let e = api(c.emails().get("x").unwrap_err());
    assert!(e.is_not_found() && !e.is_server() && !e.is_bad_request());
}

#[test]
fn rate_limit_helper() {
    let m = Mock::new(vec![
        api_err(429, "rate_limited", "slow"),
        reply_h(200, &[], RECEIPT),
    ]);
    let (c, sleeps) = m.client();
    c.emails().send(&send_req()).unwrap();
    assert_eq!(m.reqs().len(), 2);
    assert_eq!(sleeps.lock().unwrap().len(), 1);
}

#[test]
fn details_resource_id_and_header_request_id() {
    let body = r#"{"error":{"code":"validation_failed","message":"bad","details":[{"field":"to","message":"required"}],"resource_id":"dom_9"}}"#;
    let m = Mock::new(vec![reply_h(422, &[("X-Request-Id", "hdr_7")], body)]);
    let (c, _) = m.client();
    let e = api(c.emails().send(&send_req()).unwrap_err());
    assert!(e.is_validation());
    assert_eq!(e.details.len(), 1);
    assert_eq!(e.details[0].field, "to");
    assert_eq!(e.details[0].message, "required");
    assert_eq!(e.resource_id.as_deref(), Some("dom_9"));
    assert_eq!(e.request_id.as_deref(), Some("hdr_7"));
}

#[test]
fn non_envelope_error_is_unexpected_response() {
    let m = Mock::new(vec![reply(502, "<html>Bad gateway</html>")]);
    let c = Client::builder(KEY)
        .base_url(&m.base_url)
        .max_retries(0)
        .build();
    let e = api(c.usage().get().unwrap_err());
    assert_eq!(e.status, 502);
    assert_eq!(e.code, "unexpected_response");
    assert!(e.is_server());
}

#[test]
fn retry_after_header_is_waited_and_reported() {
    let m = Mock::new(vec![
        reply_h(
            429,
            &[("Retry-After", "3")],
            r#"{"error":{"code":"rate_limited","message":"x"}}"#,
        ),
        reply(200, r#"{"data":{"remaining":5}}"#),
    ]);
    let (c, sleeps) = m.client();
    assert_eq!(c.usage().get().unwrap().remaining, 5);
    assert_eq!(*sleeps.lock().unwrap(), vec![Duration::from_secs(3)]);

    let m = Mock::new(vec![reply_h(429, &[("Retry-After", "2")], "{}")]);
    let c = Client::builder(KEY)
        .base_url(&m.base_url)
        .max_retries(0)
        .build();
    let e = api(c.usage().get().unwrap_err());
    assert_eq!(e.retry_after, Some(Duration::from_secs(2)));
}

#[test]
fn retry_after_over_cap_raises_immediately() {
    let m = Mock::new(vec![
        reply_h(429, &[("Retry-After", "61")], "{}"),
        reply(200, "{}"),
    ]);
    let (c, sleeps) = m.client();
    let e = api(c.emails().send(&send_req()).unwrap_err());
    assert!(e.is_rate_limit());
    assert_eq!(e.retry_after, Some(Duration::from_secs(61)));
    assert_eq!(m.reqs().len(), 1);
    assert!(sleeps.lock().unwrap().is_empty());
}

#[test]
fn a_429_is_retried_even_for_unkeyed_writes() {
    let m = Mock::new(vec![
        reply_h(
            429,
            &[("Retry-After", "1")],
            r#"{"error":{"code":"rate_limited","message":"x"}}"#,
        ),
        reply(201, r#"{"data":{"id":"dom_1","name":"a.test"}}"#),
    ]);
    let (c, _) = m.client();
    assert_eq!(c.domains().create("a.test").unwrap().id, "dom_1");
    assert_eq!(m.reqs().len(), 2);
}

#[test]
fn get_retries_5xx_with_backoff_in_range() {
    let m = Mock::new(vec![
        api_err(500, "internal", "x"),
        api_err(503, "unavailable", "x"),
        reply(200, r#"{"data":{"remaining":1}}"#),
    ]);
    let (c, sleeps) = m.client();
    assert_eq!(c.usage().get().unwrap().remaining, 1);
    let s = sleeps.lock().unwrap();
    assert_eq!(s.len(), 2);
    assert!(s[0] <= Duration::from_millis(500));
    assert!(s[1] <= Duration::from_millis(1000));
}

#[test]
fn keyed_send_retries_5xx_with_the_same_key() {
    let m = Mock::new(vec![api_err(502, "bad_gateway", "x"), reply(202, RECEIPT)]);
    let (c, _) = m.client();
    c.emails().send(&send_req()).unwrap();
    let reqs = m.reqs();
    assert_eq!(reqs.len(), 2);
    let k = reqs[0].header("idempotency-key").unwrap();
    assert_eq!(Some(k), reqs[1].header("idempotency-key"));
}

#[test]
fn network_error_is_retried_for_gets_and_sends() {
    let m = Mock::new(vec![Step::Drop, reply(200, r#"{"data":{"remaining":2}}"#)]);
    let (c, _) = m.client();
    assert_eq!(c.usage().get().unwrap().remaining, 2);

    let m = Mock::new(vec![Step::Drop, reply(202, RECEIPT)]);
    let (c, _) = m.client();
    c.emails().send(&send_req()).unwrap();
    let reqs = m.reqs();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].header("idempotency-key"),
        reqs[1].header("idempotency-key")
    );
}

#[test]
fn unkeyed_writes_are_not_retried_after_5xx_or_network_error() {
    let m = Mock::new(vec![
        api_err(500, "internal", "x"),
        reply(201, r#"{"data":{"id":"d"}}"#),
    ]);
    let (c, _) = m.client();
    assert!(api(c.domains().create("a.test").unwrap_err()).is_server());
    assert_eq!(m.reqs().len(), 1);

    let m = Mock::new(vec![Step::Drop, reply(201, r#"{"data":{"id":"w"}}"#)]);
    let (c, _) = m.client();
    let req = ravasta::CreateWebhookRequest {
        url: "https://x.test/h".into(),
        ..Default::default()
    };
    assert!(matches!(
        c.webhooks().create(&req).unwrap_err(),
        Error::Connection(_)
    ));
    assert_eq!(m.reqs().len(), 1);
}

#[test]
fn gives_up_after_max_retries() {
    let m = Mock::new(vec![
        api_err(500, "a", "x"),
        api_err(500, "b", "x"),
        api_err(500, "last", "x"),
        reply(200, "{}"),
    ]);
    let (c, sleeps) = m.client();
    let e = api(c.usage().get().unwrap_err());
    assert_eq!(e.code, "last");
    assert_eq!(m.reqs().len(), 3);
    assert_eq!(sleeps.lock().unwrap().len(), 2);

    let m = Mock::new(vec![api_err(500, "a", "x"), reply(200, "{}")]);
    let c = Client::builder(KEY)
        .base_url(&m.base_url)
        .max_retries(0)
        .build();
    assert!(c.usage().get().is_err());
    assert_eq!(m.reqs().len(), 1);
}

#[test]
fn timeout_is_a_connection_error() {
    let m = Mock::new(vec![Step::Hang(1500)]);
    let c = Client::builder(KEY)
        .base_url(&m.base_url)
        .timeout(Duration::from_millis(150))
        .max_retries(0)
        .build();
    assert!(matches!(c.usage().get().unwrap_err(), Error::Connection(_)));
}

#[test]
fn refused_connection_is_a_connection_error() {
    let url = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let c = Client::builder(KEY).base_url(url).max_retries(0).build();
    assert!(matches!(c.usage().get().unwrap_err(), Error::Connection(_)));
}

#[test]
fn redirects_are_not_followed() {
    let m = Mock::new(vec![
        reply_h(302, &[("Location", "http://127.0.0.1:1/x")], ""),
        reply(200, "{}"),
    ]);
    let (c, _) = m.client();
    let e = api(c.usage().get().unwrap_err());
    assert_eq!(e.status, 302);
    assert_eq!(e.kind(), ErrorKind::Other);
    assert_eq!(m.reqs().len(), 1);
}

#[test]
fn given_and_generated_idempotency_keys() {
    let m = Mock::new(vec![
        reply(202, RECEIPT),
        reply(202, RECEIPT),
        reply(202, RECEIPT),
    ]);
    let (c, _) = m.client();
    c.emails().send_with_key(&send_req(), "order-42").unwrap();
    c.emails().send(&send_req()).unwrap();
    c.emails().send(&send_req()).unwrap();
    let reqs = m.reqs();
    assert_eq!(reqs[0].header("idempotency-key"), Some("order-42"));
    let k1 = reqs[1].header("idempotency-key").unwrap();
    let k2 = reqs[2].header("idempotency-key").unwrap();
    assert!(k1.starts_with("ravasta-rust-") && k1.len() > "ravasta-rust-".len() + 16);
    assert_ne!(k1, k2);
}

#[test]
fn batch_send_is_keyed_and_wrapped() {
    let m = Mock::new(vec![reply(
        202,
        r#"{"data":[{"id":"a","status":"queued"},{"id":"b","status":"queued"}]}"#,
    )]);
    let (c, _) = m.client();
    let out = c.emails().send_batch(&[send_req(), send_req()]).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[1].id, "b");
    let req = &m.reqs()[0];
    assert_eq!(req.target, "/v1/emails/batch");
    assert!(req
        .header("idempotency-key")
        .unwrap()
        .starts_with("ravasta-rust-"));
    assert_eq!(req.json()["emails"].as_array().unwrap().len(), 2);
}

#[test]
fn base_url_trailing_slash_is_trimmed() {
    let m = Mock::new(vec![reply(200, r#"{"data":{}}"#)]);
    let c = Client::builder(KEY)
        .base_url(format!("{}/", m.base_url))
        .build();
    c.usage().get().unwrap();
    assert_eq!(m.reqs()[0].target, "/v1/usage");
}

#[test]
fn key_never_leaks() {
    let c = Client::new(KEY);
    assert!(!format!("{c:?}").contains(KEY));
    assert!(!format!("{c:#?}").contains(KEY));
    assert!(!format!("{:?}", Client::builder(KEY)).contains(KEY));

    let m = Mock::new(vec![api_err(401, "invalid_api_key", "bad key")]);
    let c = Client::builder(KEY)
        .base_url(&m.base_url)
        .max_retries(0)
        .build();
    let e = c.usage().get().unwrap_err();
    assert!(!format!("{e} {e:?}").contains(KEY));

    // A connection failure to a host that echoes nothing.
    let url = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let c = Client::builder(KEY).base_url(url).max_retries(0).build();
    let e = c.usage().get().unwrap_err();
    assert!(!format!("{e} {e:?}").contains(KEY));
}
