//! Blocking client for the Ravasta developer API (the `/v1` routes,
//! authenticated with an API key).
//!
//! ```no_run
//! use ravasta::{Client, SendEmailRequest};
//!
//! let client = Client::new(std::env::var("RAVASTA_API_KEY").unwrap());
//! let receipt = client.emails().send(&SendEmailRequest {
//!     from: "Shop <orders@shop.example>".into(),
//!     to: vec!["ann@example.org".into()],
//!     subject: "Your order".into(),
//!     text: "Thanks!".into(),
//!     ..Default::default()
//! })?;
//! println!("{}", receipt.id);
//! # Ok::<(), ravasta::Error>(())
//! ```

#![allow(clippy::result_large_err)] // Error::Api carries the full ApiError by design

mod client;
mod error;
mod models;
mod services;
mod webhook;

pub use client::{Client, ClientBuilder, DEFAULT_BASE_URL, VERSION};
pub use error::{ApiError, Error, ErrorKind, FieldError};
pub use models::*;
pub use services::{Domains, Emails, EventIter, Events, ListEventsParams, Usages, Webhooks};
pub use webhook::{
    sign_webhook, verify_webhook, WebhookError, HEADER_WEBHOOK_ID, HEADER_WEBHOOK_SIGNATURE,
    HEADER_WEBHOOK_TIMESTAMP, WEBHOOK_TOLERANCE_SECS,
};
