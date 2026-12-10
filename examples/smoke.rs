//! Sends one email against a running API.
//!
//! RAVASTA_API_KEY=... RAVASTA_BASE_URL=http://localhost:8090 \
//! RAVASTA_FROM=orders@shop.test RAVASTA_TO=ann@example.org cargo run --example smoke

use ravasta::{Client, SendEmailRequest};

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn main() {
    let Ok(key) = std::env::var("RAVASTA_API_KEY") else {
        eprintln!("set RAVASTA_API_KEY");
        std::process::exit(2);
    };
    let mut builder = Client::builder(key);
    if let Ok(url) = std::env::var("RAVASTA_BASE_URL") {
        builder = builder.base_url(url);
    }
    let client = builder.build();

    let request = SendEmailRequest {
        from: env_or("RAVASTA_FROM", "orders@shop.test"),
        to: vec![env_or("RAVASTA_TO", "ann@example.org")],
        subject: "Ravasta Rust SDK smoke test".into(),
        text: "It works.".into(),
        ..Default::default()
    };
    match client.emails().send(&request) {
        Ok(receipt) => println!("queued {}", receipt.id),
        Err(err) => {
            eprintln!("send failed: {err}");
            std::process::exit(1);
        }
    }
}
