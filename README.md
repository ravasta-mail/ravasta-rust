# ravasta (Rust)

Rust client for the Ravasta developer API (`/v1`, API-key authenticated).

The client is **blocking** (it uses `ureq`), which keeps the dependency tree
small. From async code, call it through `tokio::task::spawn_blocking` (or the
equivalent of your runtime). `Client` is cheap to clone and safe to share
between threads.

```toml
[dependencies]
ravasta = "0.1"
```

## Quick start

```rust
use ravasta::{Client, SendEmailRequest};

let client = Client::new(std::env::var("RAVASTA_API_KEY")?);
// optional: Client::builder(key).base_url(..).timeout(..).max_retries(..).agent(..).build()

let receipt = client.emails().send_with_key(
    &SendEmailRequest {
        from: "Shop <orders@shop.example>".into(),
        to: vec!["ann@example.org".into()],
        subject: "Your order".into(),
        text: "Thanks!".into(),
        ..Default::default()
    },
    "order-42",
)?;
println!("{} replayed={}", receipt.id, receipt.replayed);
```

The base URL is the host only (`http://localhost:8090`); the client adds `/v1`.

Timestamps are kept as RFC 3339 `String`s (no date dependency); parse them with
the date crate of your choice. A template send sets `template_id` (and
`template_data`) and leaves `subject`, `html` and `text` empty: empty values are
left out of the request. Attachments take `content: Vec<u8>` and are put in
base64 for you.

## Surface

| Call | Endpoint |
| --- | --- |
| `emails().send`, `send_with_key`, `send_batch`, `send_batch_with_key`, `get` | `POST /v1/emails`, `POST /v1/emails/batch`, `GET /v1/emails/{id}` |
| `events().list`, `events().iter` | `GET /v1/events` |
| `usage().get` | `GET /v1/usage` |
| `domains().create`, `get`, `dns` | `POST /v1/domains`, `GET /v1/domains/{id}`, `.../dns` |
| `webhooks().create` | `POST /v1/webhooks` |
| `verify_webhook`, `sign_webhook` | signature helpers |

The API has no domain list or webhook list on `/v1`, so the SDK has none.

## Idempotency and retries

Sends always carry an `Idempotency-Key` (yours, or a random `ravasta-rust-...`
one), reused on every retry. Requests are repeated up to `max_retries`
(default 2) times with exponential backoff and full jitter on: 429 (waiting
`Retry-After`; if it exceeds 60 s the error is returned instead), 5xx and network
errors for GETs and sends. `domains().create` and `webhooks().create` are not
repeated after a 5xx or network error, because the API cannot de-duplicate
them; a 429 is always safe to repeat. Redirects are never followed.

## Errors

Every call returns `Result<_, ravasta::Error>`:

* `Error::Api(ApiError)`: a non-2xx answer, with `status`, `code`, `message`,
  `request_id`, `details`, `resource_id` and `retry_after`.
* `Error::Connection(String)`: no HTTP answer (DNS, TCP, TLS, timeout).
* `Error::Decode(String)`: a 2xx answer whose body was not understood.

```rust
match client.emails().get("em_1") {
    Err(ravasta::Error::Api(e)) if e.is_not_found() => println!("no such email"),
    Err(ravasta::Error::Api(e)) if e.is_validation() => {
        for d in &e.details { println!("{}: {}", d.field, d.message); }
    }
    other => { other?; }
}
```

`ApiError::kind()` returns an `ErrorKind` (`BadRequest`, `Authentication`,
`PermissionDenied`, `NotFound`, `Conflict`, `Validation`, `RateLimit`, `Server`,
`Other`), and there are matching helpers: `is_bad_request`, `is_authentication`,
`is_permission_denied`, `is_not_found`, `is_conflict`, `is_validation`,
`is_rate_limit`, `is_server`. A body that is not the API's envelope (a proxy's
HTML page) gives code `unexpected_response`. The API key never appears in
errors, and `Debug` of the client prints `***` for it.

## Pagination

```rust
for event in client.events().iter(ravasta::ListEventsParams {
    email_id: Some("em_1".into()),
    ..Default::default()
}) {
    println!("{}", event?.kind);
}
```

`iter` is an `Iterator<Item = Result<Event, Error>>` that fetches pages lazily; an
error is yielded once and ends the iteration. `events().list` returns one page
(`data`, `has_more`, `next_cursor`).

## Verifying webhooks

Use the raw request body, not re-encoded JSON:

```rust
let result = ravasta::verify_webhook(
    &secret,                // "whsec_..." as returned when the webhook was created
    timestamp_header,       // Webhook-Timestamp
    signature_header,       // Webhook-Signature, possibly several "v1=..." values
    &raw_body,
    None,                   // now in Unix seconds; None uses the current time
);
// Err(WebhookError::Signature) or Err(WebhookError::Stale) (more than 5 minutes off)
```

## Tests and smoke run

Tests run in Docker (no local Rust needed). From Git Bash:

```
MSYS_NO_PATHCONV=1 docker run --rm --memory=2g --cpus=2 \
  -v "$PWD:/work" -v ravasta-sdk-rust-cache:/usr/local/cargo/registry \
  -v ravasta-sdk-rust-target:/work/target -w /work rust:1-slim cargo test
```

Live smoke: set `RAVASTA_API_KEY` (and `RAVASTA_BASE_URL`), then
`cargo run --example smoke`.
