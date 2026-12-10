use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::error::{ApiError, Error, FieldError};
use crate::services::{Domains, Emails, Events, Usages, Webhooks};

/// Sent in the User-Agent as `ravasta-rust/<VERSION>`.
pub const VERSION: &str = "0.1.0";

/// The host of the developer API; the client adds `/v1`.
pub const DEFAULT_BASE_URL: &str = "https://api.ravasta.com";

const BACKOFF_BASE_MS: u64 = 500;
const BACKOFF_CAP_MS: u64 = 8_000;
/// A longer `Retry-After` is reported, not slept through.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_BODY: u64 = 16 << 20;

type Sleeper = Arc<dyn Fn(Duration) + Send + Sync>;

struct Inner {
    api_key: String, // never logged or included in errors
    base_url: String,
    agent: ureq::Agent,
    max_retries: u32,
    sleep: Sleeper,
}

/// Talks to the developer API. Blocking; cheap to clone and safe to share
/// between threads.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

/// Configures a [`Client`].
pub struct ClientBuilder {
    api_key: String,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
    agent: Option<ureq::Agent>,
    sleep: Option<Sleeper>,
}

impl ClientBuilder {
    /// Points the client at another host, e.g. `http://localhost:8090`.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into().trim_end_matches('/').to_string();
        self
    }
    /// Per-attempt timeout of the default HTTP agent (default 30 s). Ignored
    /// when an agent is supplied.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// How many times a request may be repeated (default 2; 0 turns retries off).
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }
    /// Supplies the HTTP layer. Build it with `.redirects(0)`: a redirect
    /// would resend the API key.
    pub fn agent(mut self, agent: ureq::Agent) -> Self {
        self.agent = Some(agent);
        self
    }
    /// Replaces how the client waits between retries (mainly for tests).
    pub fn sleep(mut self, f: impl Fn(Duration) + Send + Sync + 'static) -> Self {
        self.sleep = Some(Arc::new(f));
        self
    }
    pub fn build(self) -> Client {
        let agent = self.agent.unwrap_or_else(|| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout(self.timeout)
                .user_agent(&format!("ravasta-rust/{VERSION}"))
                .build()
        });
        Client {
            inner: Arc::new(Inner {
                api_key: self.api_key,
                base_url: self.base_url,
                agent,
                max_retries: self.max_retries,
                sleep: self.sleep.unwrap_or_else(|| Arc::new(std::thread::sleep)),
            }),
        }
    }
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientBuilder { api_key: *** }")
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("api_key", &"***")
            .field("base_url", &self.inner.base_url)
            .field("max_retries", &self.inner.max_retries)
            .finish()
    }
}

/// One HTTP call, before retries.
pub(crate) struct Call {
    pub method: &'static str,
    pub path: String,
    pub query: Vec<(&'static str, String)>,
    pub body: Option<Vec<u8>>,
    pub idempotency_key: Option<String>,
    /// The same request may be sent again after a 5xx or a network error
    /// (GETs, and sends carrying an idempotency key).
    pub repeatable: bool,
}

pub(crate) struct Reply {
    pub body: Vec<u8>,
    pub replayed: bool,
}

struct Raw {
    status: u16,
    body: Vec<u8>,
    request_id: Option<String>,
    retry_after: Option<String>,
    replayed: bool,
}

impl Client {
    /// A client with the default options.
    pub fn new(api_key: impl Into<String>) -> Client {
        Client::builder(api_key).build()
    }

    pub fn builder(api_key: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_string(),
            timeout: Duration::from_secs(30),
            max_retries: 2,
            agent: None,
            sleep: None,
        }
    }

    pub fn emails(&self) -> Emails<'_> {
        Emails { c: self }
    }
    pub fn events(&self) -> Events<'_> {
        Events { c: self }
    }
    pub fn usage(&self) -> Usages<'_> {
        Usages { c: self }
    }
    pub fn domains(&self) -> Domains<'_> {
        Domains { c: self }
    }
    pub fn webhooks(&self) -> Webhooks<'_> {
        Webhooks { c: self }
    }

    /// Sends the call with retries and returns the raw 2xx body.
    pub(crate) fn send(&self, call: &Call) -> Result<Reply, Error> {
        let mut attempt = 0u32;
        loop {
            let (err, wait, retry) = match self.attempt(call) {
                Err(msg) => (Error::Connection(self.redact(msg)), None, call.repeatable),
                Ok(r) if (200..300).contains(&r.status) => {
                    return Ok(Reply {
                        body: r.body,
                        replayed: r.replayed,
                    })
                }
                Ok(r) => {
                    let ae = parse_error(&r);
                    // A 429 was refused before it ran, so any request may repeat.
                    let retry = (ae.status == 429
                        && ae.retry_after.is_none_or(|d| d <= MAX_RETRY_AFTER))
                        || (ae.status >= 500 && call.repeatable);
                    let wait = ae.retry_after;
                    (Error::Api(ae), wait, retry)
                }
            };
            if !retry || attempt >= self.inner.max_retries {
                return Err(err);
            }
            (self.inner.sleep)(wait.unwrap_or_else(|| backoff(attempt)));
            attempt += 1;
        }
    }

    /// Sends the call and decodes the envelope's `data` member.
    pub(crate) fn call_data<T: DeserializeOwned>(&self, call: &Call) -> Result<(T, bool), Error> {
        let reply = self.send(call)?;
        Ok((decode_data(&reply.body)?, reply.replayed))
    }

    fn attempt(&self, call: &Call) -> Result<Raw, String> {
        let url = format!("{}/v1{}", self.inner.base_url, call.path);
        let mut req = self
            .inner
            .agent
            .request(call.method, &url)
            .set("Authorization", &format!("Bearer {}", self.inner.api_key))
            .set("User-Agent", &format!("ravasta-rust/{VERSION}"))
            .set("Accept", "application/json");
        for (k, v) in &call.query {
            req = req.query(k, v);
        }
        if let Some(key) = &call.idempotency_key {
            req = req.set("Idempotency-Key", key);
        }
        let result = match &call.body {
            Some(b) => req.set("Content-Type", "application/json").send_bytes(b),
            None => req.call(),
        };
        let resp = match result {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => return Err(t.to_string()),
        };
        let status = resp.status();
        let request_id = resp.header("X-Request-Id").map(str::to_string);
        let retry_after = resp.header("Retry-After").map(str::to_string);
        let replayed = resp.header("Idempotent-Replayed") == Some("true");
        let mut body = Vec::new();
        resp.into_reader()
            .take(MAX_BODY)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        Ok(Raw {
            status,
            body,
            request_id,
            retry_after,
            replayed,
        })
    }

    /// Belt and braces: transport errors carry the URL, never the headers,
    /// but the key must not leak from any error text.
    fn redact(&self, msg: String) -> String {
        let key = &self.inner.api_key;
        if !key.is_empty() && msg.contains(key.as_str()) {
            "request failed (details withheld: they contained the API key)".to_string()
        } else {
            msg
        }
    }
}

fn decode_data<T: DeserializeOwned>(raw: &[u8]) -> Result<T, Error> {
    #[derive(Deserialize)]
    struct Env<T> {
        data: T,
    }
    serde_json::from_slice::<Env<T>>(raw)
        .map(|e| e.data)
        .map_err(|e| Error::Decode(e.to_string()))
}

fn parse_error(r: &Raw) -> ApiError {
    #[derive(Deserialize, Default)]
    struct Body {
        #[serde(default)]
        code: String,
        #[serde(default)]
        message: String,
        #[serde(default)]
        request_id: String,
        #[serde(default)]
        details: Vec<FieldError>,
        #[serde(default)]
        resource_id: String,
    }
    #[derive(Deserialize)]
    struct Env {
        error: Body,
    }
    let mut e = ApiError {
        status: r.status,
        code: "unexpected_response".to_string(),
        message: format!("HTTP {}", r.status),
        request_id: r.request_id.clone(),
        details: Vec::new(),
        resource_id: None,
        retry_after: None,
    };
    if let Ok(env) = serde_json::from_slice::<Env>(&r.body) {
        let b = env.error;
        if !b.code.is_empty() {
            e.code = b.code;
            e.message = b.message;
            e.details = b.details;
            if !b.resource_id.is_empty() {
                e.resource_id = Some(b.resource_id);
            }
            if !b.request_id.is_empty() {
                e.request_id = Some(b.request_id);
            }
        }
    }
    if let Some(secs) = r
        .retry_after
        .as_deref()
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        if secs > 0 {
            e.retry_after = Some(Duration::from_secs(secs));
        }
    }
    e
}

/// Exponential with full jitter, so clients that failed together do not
/// retry together: `uniform(0, min(8 s, 0.5 s * 2^attempt))`.
fn backoff(attempt: u32) -> Duration {
    let ceiling = BACKOFF_BASE_MS
        .checked_shl(attempt)
        .map_or(BACKOFF_CAP_MS, |d| d.min(BACKOFF_CAP_MS));
    Duration::from_millis((fastrand::f64() * ceiling as f64) as u64)
}

pub(crate) fn new_idempotency_key() -> String {
    format!("ravasta-rust-{:032x}", fastrand::u128(..))
}
