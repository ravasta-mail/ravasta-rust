#![allow(dead_code)]
//! A scripted mock HTTP server on a free localhost port.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ravasta::Client;

pub const KEY: &str = "rvk_live_supersecretkey123";

pub enum Step {
    Reply {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: String,
    },
    /// Close the connection without answering.
    Drop,
    /// Wait this many ms, then answer 200 (the client should time out first).
    Hang(u64),
}

pub fn reply(status: u16, body: &str) -> Step {
    Step::Reply {
        status,
        headers: vec![],
        body: body.to_string(),
    }
}

pub fn reply_h(status: u16, headers: &[(&'static str, &str)], body: &str) -> Step {
    Step::Reply {
        status,
        headers: headers.iter().map(|(k, v)| (*k, v.to_string())).collect(),
        body: body.to_string(),
    }
}

pub fn api_err(status: u16, code: &str, message: &str) -> Step {
    reply(
        status,
        &format!(r#"{{"error":{{"code":"{code}","message":"{message}","request_id":"req_1"}}}}"#),
    )
}

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(String::as_str)
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

pub struct Mock {
    pub base_url: String,
    reqs: Arc<Mutex<Vec<Recorded>>>,
}

impl Mock {
    pub fn new(steps: Vec<Step>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let reqs = Arc::new(Mutex::new(Vec::new()));
        let log = reqs.clone();
        std::thread::spawn(move || {
            let mut steps = steps.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some(rec) = read_request(&mut stream) else {
                    continue;
                };
                log.lock().unwrap().push(rec);
                let step = steps
                    .next()
                    .unwrap_or_else(|| reply(599, "script exhausted"));
                match step {
                    Step::Drop => {}
                    Step::Hang(ms) => {
                        std::thread::sleep(Duration::from_millis(ms));
                        write_reply(&mut stream, 200, &[], r#"{"data":{}}"#);
                    }
                    Step::Reply {
                        status,
                        headers,
                        body,
                    } => write_reply(&mut stream, status, &headers, &body),
                }
            }
        });
        Mock { base_url, reqs }
    }

    pub fn reqs(&self) -> Vec<Recorded> {
        self.reqs.lock().unwrap().clone()
    }

    /// A client with a recorded, non-sleeping wait between retries.
    pub fn client(&self) -> (Client, Arc<Mutex<Vec<Duration>>>) {
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        let s = sleeps.clone();
        let c = Client::builder(KEY)
            .base_url(&self.base_url)
            .sleep(move |d| s.lock().unwrap().push(d))
            .build();
        (c, sleeps)
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<Recorded> {
    let mut r = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut l = String::new();
        r.read_line(&mut l).ok()?;
        let l = l.trim_end();
        if l.is_empty() {
            break;
        }
        let (k, v) = l.split_once(':')?;
        headers.insert(k.to_lowercase(), v.trim().to_string());
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    Some(Recorded {
        method,
        target,
        headers,
        body,
    })
}

fn write_reply(
    stream: &mut std::net::TcpStream,
    status: u16,
    headers: &[(&str, String)],
    body: &str,
) {
    let mut out = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

pub const RECEIPT: &str =
    r#"{"data":{"id":"em_1","status":"queued","stream":"transactional","test_mode":false}}"#;

pub fn send_req() -> ravasta::SendEmailRequest {
    ravasta::SendEmailRequest {
        from: "a@shop.test".into(),
        to: vec!["b@example.org".into()],
        subject: "Hi".into(),
        text: "Hello".into(),
        ..Default::default()
    }
}
