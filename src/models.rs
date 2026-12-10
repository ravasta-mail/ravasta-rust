//! Request and response models. Timestamps are RFC 3339 strings.

use std::collections::BTreeMap;

use base64::Engine;
use serde::{Deserialize, Serialize, Serializer};

/// The kind of email; streams do not share sending controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Transactional,
    Marketing,
    Promotional,
}

/// One message. Give `subject` with `html`, `text` or both; or give
/// `template_id` alone, which sends that template's published version. Empty
/// strings and empty lists are left out of the request.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SendEmailRequest {
    pub from: String,
    pub to: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cc: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bcc: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reply_to: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub subject: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub html: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tags: BTreeMap<String, String>,
    /// Defaults on the server to transactional, or to the template's category.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<Stream>,
    /// Replaces `subject`, `html` and `text`, which must then be empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub template_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_data: Option<TemplateData>,
    /// Up to 10 files, at most 25 MB together.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// A file sent with a message. `content` is the file's bytes; they are put in
/// base64 for you.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Attachment {
    pub filename: String,
    #[serde(serialize_with = "as_base64")]
    pub content: Vec<u8>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_type: String,
    /// Makes the file a picture shown inside the HTML body (`cid:logo`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_id: String,
}

fn as_base64<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Values for a template's merge tags.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TemplateData {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub first_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_name: String,
    /// Defaults to the first `to` address.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    /// Fills `{{fields.<key>}}`; values are strings, numbers or booleans.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, serde_json::Value>,
}

/// What the API returns for an accepted message.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EmailReceipt {
    pub id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub stream: String,
    #[serde(default)]
    pub test_mode: bool,
    /// True when the answer is the stored response of an earlier request with
    /// the same idempotency key (`Idempotent-Replayed` header).
    #[serde(skip)]
    pub replayed: bool,
}

/// The delivery state of one recipient.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MessageRecipient {
    pub email: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub reason: String,
    pub accepted_at: Option<String>,
    pub delivered_at: Option<String>,
    pub hard_bounced_at: Option<String>,
    pub soft_bounced_at: Option<String>,
    pub complained_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub failed_at: Option<String>,
}

/// A submitted email. The body is never returned.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Message {
    pub id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub stream: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub recipient_count: i64,
    #[serde(default)]
    pub test_mode: bool,
    #[serde(default)]
    pub submitted_at: String,
    #[serde(default)]
    pub recipients: Vec<MessageRecipient>,
}

/// One entry of the delivery event ledger.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Event {
    pub id: String,
    #[serde(default)]
    pub email_id: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub recipient: String,
    #[serde(default)]
    pub stream: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub test_mode: bool,
    #[serde(default)]
    pub occurred_at: String,
}

/// This month's sending against the quota.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub period_start: String,
    #[serde(default)]
    pub period_end: String,
    #[serde(default)]
    pub emails_submitted: i64,
    #[serde(default)]
    pub emails_sent: i64,
    #[serde(default)]
    pub monthly_quota: i64,
    #[serde(default)]
    pub remaining: i64,
    /// Prepaid credits that can be spent now; `remaining` already includes
    /// them. 0 from a server that does not send it.
    #[serde(default)]
    pub credit_balance: i64,
}

/// One record a domain needs, with the result of its last check.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsRecord {
    #[serde(default)]
    pub purpose: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
    pub priority: Option<i64>,
    #[serde(default)]
    pub status: String,
    pub last_checked_at: Option<String>,
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub problem_code: String,
}

/// A sending domain.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Domain {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub sending_enabled: bool,
    pub verified_at: Option<String>,
    pub last_checked_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub dns_records: Vec<DnsRecord>,
}

/// Registers an endpoint. Empty `event_types` means all.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CreateWebhookRequest {
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub event_types: Vec<String>,
}

/// A webhook endpoint. `signing_secret` is present only in the response to
/// creating it; store it then.
#[derive(Clone, Default, Deserialize)]
pub struct Webhook {
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub event_types: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub created_at: String,
    pub last_event_status: Option<String>,
    #[serde(default)]
    pub signing_secret: String,
}

impl std::fmt::Debug for Webhook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Webhook")
            .field("id", &self.id)
            .field("url", &self.url)
            .field("enabled", &self.enabled)
            .field("signing_secret", &"***")
            .finish_non_exhaustive()
    }
}
