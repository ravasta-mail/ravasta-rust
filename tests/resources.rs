mod common;

use base64::Engine;
use common::*;
use ravasta::{
    Attachment, CreateWebhookRequest, ListEventsParams, SendEmailRequest, Stream, TemplateData,
};

fn page(ids: &[&str], next: Option<&str>) -> Step {
    let events: Vec<_> = ids
        .iter()
        .map(|id| {
            serde_json::json!({"id": id, "email_id": "e1", "type": "delivered", "occurred_at": "2026-01-01T00:00:00Z"})
        })
        .collect();
    let mut p = serde_json::json!({"has_more": next.is_some()});
    if let Some(n) = next {
        p["next_cursor"] = n.into();
    }
    reply(
        200,
        &serde_json::json!({"data": events, "pagination": p}).to_string(),
    )
}

#[test]
fn events_list_query_and_page() {
    let m = Mock::new(vec![page(&["a", "b"], Some("cur2"))]);
    let (c, _) = m.client();
    let pg = c
        .events()
        .list(&ListEventsParams {
            email_id: Some("e1".into()),
            limit: Some(2),
            cursor: None,
        })
        .unwrap();
    assert_eq!(pg.data.len(), 2);
    assert_eq!(pg.data[0].kind, "delivered");
    assert_eq!(pg.data[0].occurred_at, "2026-01-01T00:00:00Z");
    assert!(pg.has_more);
    assert_eq!(pg.next_cursor.as_deref(), Some("cur2"));
    let t = &m.reqs()[0].target;
    assert!(t.starts_with("/v1/events?"));
    assert!(t.contains("email_id=e1") && t.contains("limit=2") && !t.contains("cursor"));
}

#[test]
fn events_iter_follows_cursors_lazily() {
    let m = Mock::new(vec![page(&["a", "b"], Some("c2")), page(&["c"], None)]);
    let (c, _) = m.client();
    let mut it = c.events().iter(ListEventsParams {
        limit: Some(2),
        ..Default::default()
    });
    assert_eq!(
        m.reqs().len(),
        0,
        "nothing is fetched before the first next()"
    );
    assert_eq!(it.next().unwrap().unwrap().id, "a");
    assert_eq!(it.next().unwrap().unwrap().id, "b");
    assert_eq!(m.reqs().len(), 1, "second page is fetched only when needed");
    assert_eq!(it.next().unwrap().unwrap().id, "c");
    assert!(it.next().is_none());
    let reqs = m.reqs();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].target.contains("cursor=c2"));
}

#[test]
fn events_iter_collects() {
    let m = Mock::new(vec![page(&["a"], Some("c2")), page(&["b"], None)]);
    let (c, _) = m.client();
    let ids: Vec<String> = c
        .events()
        .iter(Default::default())
        .map(|e| e.unwrap().id)
        .collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn events_iter_stops_on_error() {
    let m = Mock::new(vec![api_err(403, "insufficient_scope", "no")]);
    let (c, _) = m.client();
    let mut it = c.events().iter(Default::default());
    let e = it.next().unwrap().unwrap_err();
    assert!(e.as_api().unwrap().is_permission_denied());
    assert!(it.next().is_none());
}

#[test]
fn template_send_has_no_content_fields() {
    let m = Mock::new(vec![reply(202, RECEIPT)]);
    let (c, _) = m.client();
    let mut data = TemplateData {
        first_name: "Ann".into(),
        ..Default::default()
    };
    data.fields.insert("order".into(), serde_json::json!(42));
    c.emails()
        .send(&SendEmailRequest {
            from: "a@shop.test".into(),
            to: vec!["b@example.org".into()],
            template_id: "tpl_1".into(),
            template_data: Some(data),
            stream: Some(Stream::Marketing),
            ..Default::default()
        })
        .unwrap();
    let b = m.reqs()[0].json();
    assert_eq!(b["template_id"], "tpl_1");
    assert_eq!(b["template_data"]["first_name"], "Ann");
    assert_eq!(b["template_data"]["fields"]["order"], 42);
    assert_eq!(b["stream"], "marketing");
    for k in ["subject", "html", "text"] {
        assert!(b.get(k).is_none(), "{k} must be absent");
    }
}

#[test]
fn attachments_are_base64_on_the_wire() {
    let m = Mock::new(vec![reply(202, RECEIPT)]);
    let (c, _) = m.client();
    let mut req = send_req();
    req.attachments = vec![Attachment {
        filename: "a.bin".into(),
        content: vec![0, 1, 2, 250, 255],
        content_id: "logo".into(),
        ..Default::default()
    }];
    c.emails().send(&req).unwrap();
    let a = &m.reqs()[0].json()["attachments"][0];
    assert_eq!(a["filename"], "a.bin");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(a["content"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, [0, 1, 2, 250, 255]);
    assert_eq!(a["content_id"], "logo");
    assert!(a.get("content_type").is_none());
}

#[test]
fn emails_get_parses_recipients() {
    let body = r#"{"data":{"id":"em_1","status":"delivered","stream":"transactional","from":"a@x","subject":"Hi","to":"b@y","recipient_count":1,"test_mode":false,"submitted_at":"2026-01-01T00:00:00Z","recipients":[{"email":"b@y","type":"to","status":"delivered","delivered_at":"2026-01-01T00:00:05Z","failed_at":null}]}}"#;
    let m = Mock::new(vec![reply(200, body)]);
    let (c, _) = m.client();
    let msg = c.emails().get("em/1").unwrap();
    assert_eq!(m.reqs()[0].target, "/v1/emails/em%2F1");
    assert_eq!(msg.recipients[0].kind, "to");
    assert_eq!(
        msg.recipients[0].delivered_at.as_deref(),
        Some("2026-01-01T00:00:05Z")
    );
    assert!(msg.recipients[0].failed_at.is_none());
    assert_eq!(msg.submitted_at, "2026-01-01T00:00:00Z");
}

#[test]
fn usage_with_and_without_credit_balance() {
    let m = Mock::new(vec![
        reply(
            200,
            r#"{"data":{"emails_submitted":3,"emails_sent":2,"monthly_quota":100,"remaining":97,"credit_balance":40,"period_start":"2026-01-01T00:00:00Z"}}"#,
        ),
        reply(200, r#"{"data":{"monthly_quota":100,"remaining":97}}"#),
    ]);
    let (c, _) = m.client();
    let u = c.usage().get().unwrap();
    assert_eq!((u.credit_balance, u.remaining, u.emails_sent), (40, 97, 2));
    assert_eq!(m.reqs()[0].target, "/v1/usage");
    assert_eq!(c.usage().get().unwrap().credit_balance, 0);
}

#[test]
fn domains_create_get_dns() {
    let rec = r#"{"purpose":"spf","type":"TXT","name":"a.test","value":"v=spf1","priority":null,"status":"pending","last_checked_at":null}"#;
    let m = Mock::new(vec![
        reply(
            201,
            &format!(
                r#"{{"data":{{"id":"dom_1","name":"a.test","status":"pending","dns_records":[{rec}]}}}}"#
            ),
        ),
        reply(
            200,
            r#"{"data":{"id":"dom_1","name":"a.test","status":"verified","sending_enabled":true,"verified_at":"2026-01-02T00:00:00Z"}}"#,
        ),
        reply(200, &format!(r#"{{"data":[{rec}]}}"#)),
    ]);
    let (c, _) = m.client();
    let d = c.domains().create("a.test").unwrap();
    assert_eq!(d.dns_records[0].kind, "TXT");
    assert!(d.dns_records[0].priority.is_none());
    let d = c.domains().get("dom_1").unwrap();
    assert!(d.sending_enabled);
    assert_eq!(d.verified_at.as_deref(), Some("2026-01-02T00:00:00Z"));
    assert_eq!(c.domains().dns("dom_1").unwrap().len(), 1);
    let reqs = m.reqs();
    assert_eq!(reqs[0].json()["name"], "a.test");
    assert!(reqs[0].header("idempotency-key").is_none());
    assert_eq!(reqs[1].target, "/v1/domains/dom_1");
    assert_eq!(reqs[2].target, "/v1/domains/dom_1/dns");
}

#[test]
fn webhooks_create_returns_secret_once() {
    let m = Mock::new(vec![reply(
        201,
        r#"{"data":{"id":"wh_1","url":"https://x.test/h","enabled":true,"event_types":["email.delivered"],"signing_secret":"whsec_abc","last_event_status":null}}"#,
    )]);
    let (c, _) = m.client();
    let w = c
        .webhooks()
        .create(&CreateWebhookRequest {
            url: "https://x.test/h".into(),
            event_types: vec!["email.delivered".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(w.signing_secret, "whsec_abc");
    assert!(!format!("{w:?}").contains("whsec_abc"));
    let req = &m.reqs()[0];
    assert_eq!(req.target, "/v1/webhooks");
    let b = req.json();
    assert_eq!(b["url"], "https://x.test/h");
    assert!(b.get("description").is_none());
}
