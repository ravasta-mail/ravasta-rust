use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::client::{new_idempotency_key, Call, Client};
use crate::error::Error;
use crate::models::*;

fn path_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get(path: String, query: Vec<(&'static str, String)>) -> Call {
    Call {
        method: "GET",
        path,
        query,
        body: None,
        idempotency_key: None,
        repeatable: true,
    }
}

fn post<B: Serialize>(path: &str, body: &B, key: Option<String>) -> Result<Call, Error> {
    let body = serde_json::to_vec(body).map_err(|e| Error::Decode(e.to_string()))?;
    Ok(Call {
        method: "POST",
        path: path.to_string(),
        query: Vec::new(),
        body: Some(body),
        repeatable: key.is_some(),
        idempotency_key: key,
    })
}

/// `/v1/emails`.
pub struct Emails<'a> {
    pub(crate) c: &'a Client,
}

impl Emails<'_> {
    /// Queues one email with a random idempotency key: the API replays the
    /// stored answer for a repeated key, so the automatic retry can never
    /// send the message twice.
    pub fn send(&self, req: &SendEmailRequest) -> Result<EmailReceipt, Error> {
        self.send_with_key(req, &new_idempotency_key())
    }

    /// Like [`send`](Self::send) with your own `Idempotency-Key`.
    pub fn send_with_key(&self, req: &SendEmailRequest, key: &str) -> Result<EmailReceipt, Error> {
        let call = post("/emails", req, Some(key.to_string()))?;
        let (mut receipt, replayed): (EmailReceipt, bool) = self.c.call_data(&call)?;
        receipt.replayed = replayed;
        Ok(receipt)
    }

    /// Queues up to 100 emails, all or nothing. One receipt per message, in order.
    pub fn send_batch(&self, emails: &[SendEmailRequest]) -> Result<Vec<EmailReceipt>, Error> {
        self.send_batch_with_key(emails, &new_idempotency_key())
    }

    /// Like [`send_batch`](Self::send_batch) with your own `Idempotency-Key`.
    pub fn send_batch_with_key(
        &self,
        emails: &[SendEmailRequest],
        key: &str,
    ) -> Result<Vec<EmailReceipt>, Error> {
        #[derive(Serialize)]
        struct Batch<'a> {
            emails: &'a [SendEmailRequest],
        }
        let call = post("/emails/batch", &Batch { emails }, Some(key.to_string()))?;
        let (mut receipts, replayed): (Vec<EmailReceipt>, bool) = self.c.call_data(&call)?;
        for r in &mut receipts {
            r.replayed = replayed;
        }
        Ok(receipts)
    }

    /// Returns an email with the status of each recipient.
    pub fn get(&self, id: &str) -> Result<Message, Error> {
        Ok(self
            .c
            .call_data(&get(format!("/emails/{}", path_escape(id)), vec![]))?
            .0)
    }
}

/// `/v1/usage`.
pub struct Usages<'a> {
    pub(crate) c: &'a Client,
}

impl Usages<'_> {
    /// This month's sending against the quota.
    pub fn get(&self) -> Result<Usage, Error> {
        Ok(self.c.call_data(&get("/usage".to_string(), vec![]))?.0)
    }
}

/// `/v1/domains`.
pub struct Domains<'a> {
    pub(crate) c: &'a Client,
}

impl Domains<'_> {
    /// Registers a sending domain and returns the DNS records to publish. Not
    /// retried after a 5xx or a network error: the API has no idempotency
    /// key for it.
    pub fn create(&self, name: &str) -> Result<Domain, Error> {
        let call = post("/domains", &serde_json::json!({ "name": name }), None)?;
        Ok(self.c.call_data(&call)?.0)
    }

    /// Returns a domain with its DNS records.
    pub fn get(&self, id: &str) -> Result<Domain, Error> {
        Ok(self
            .c
            .call_data(&get(format!("/domains/{}", path_escape(id)), vec![]))?
            .0)
    }

    /// Returns only the records a domain needs.
    pub fn dns(&self, id: &str) -> Result<Vec<DnsRecord>, Error> {
        let path = format!("/domains/{}/dns", path_escape(id));
        Ok(self.c.call_data(&get(path, vec![]))?.0)
    }
}

/// `/v1/webhooks`.
pub struct Webhooks<'a> {
    pub(crate) c: &'a Client,
}

impl Webhooks<'_> {
    /// Registers an endpoint. The returned `signing_secret` is shown once.
    /// Not retried after a 5xx or a network error.
    pub fn create(&self, req: &CreateWebhookRequest) -> Result<Webhook, Error> {
        Ok(self.c.call_data(&post("/webhooks", req, None)?)?.0)
    }
}

/// Filters and pages the event ledger. Unset values are left out.
#[derive(Debug, Clone, Default)]
pub struct ListEventsParams {
    pub email_id: Option<String>,
    /// 1 to 100, server default 25.
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

impl ListEventsParams {
    fn query(&self) -> Vec<(&'static str, String)> {
        let mut q = Vec::new();
        if let Some(v) = &self.email_id {
            q.push(("email_id", v.clone()));
        }
        if let Some(v) = self.limit {
            q.push(("limit", v.to_string()));
        }
        if let Some(v) = &self.cursor {
            q.push(("cursor", v.clone()));
        }
        q
    }
}

/// One page of events, newest first.
#[derive(Debug, Clone, Default)]
pub struct EventPage {
    pub data: Vec<Event>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

/// `/v1/events`.
pub struct Events<'a> {
    pub(crate) c: &'a Client,
}

impl Events<'_> {
    /// Fetches one page.
    pub fn list(&self, params: &ListEventsParams) -> Result<EventPage, Error> {
        #[derive(Deserialize, Default)]
        struct Pagination {
            #[serde(default)]
            has_more: bool,
            next_cursor: Option<String>,
        }
        #[derive(Deserialize)]
        struct Env {
            data: Vec<Event>,
            #[serde(default)]
            pagination: Pagination,
        }
        let reply = self.c.send(&get("/events".to_string(), params.query()))?;
        let env: Env =
            serde_json::from_slice(&reply.body).map_err(|e| Error::Decode(e.to_string()))?;
        Ok(EventPage {
            data: env.data,
            has_more: env.pagination.has_more,
            next_cursor: env.pagination.next_cursor.filter(|c| !c.is_empty()),
        })
    }

    /// Walks every event across pages, fetching each page lazily. An API
    /// error is yielded once and ends the iteration.
    pub fn iter(&self, params: ListEventsParams) -> EventIter {
        EventIter {
            client: self.c.clone(),
            params,
            buf: VecDeque::new(),
            more: true,
            begun: false,
            done: false,
        }
    }
}

/// Iterator over all events; see [`Events::iter`].
pub struct EventIter {
    client: Client,
    params: ListEventsParams,
    buf: VecDeque<Event>,
    more: bool,
    begun: bool,
    done: bool,
}

impl Iterator for EventIter {
    type Item = Result<Event, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(e) = self.buf.pop_front() {
                return Some(Ok(e));
            }
            if self.done || (self.begun && !self.more) {
                return None;
            }
            match self.client.events().list(&self.params) {
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
                Ok(page) => {
                    self.begun = true;
                    self.more = page.has_more && page.next_cursor.is_some();
                    self.params.cursor = page.next_cursor;
                    self.buf = page.data.into();
                }
            }
        }
    }
}
