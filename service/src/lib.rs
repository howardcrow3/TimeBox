//! The TimeBox sync service. `docs/SYNC.md` says what it does; what it must never do is open private
//! tasks, or write a body, code, token or key to the log.
mod db;
mod devices;
mod mcp;
mod oauth;
mod signin;

use std::collections::HashMap;

pub use db::Db;
use serde::Serialize;
use sha2::{Digest, Sha256};
pub use signin::SignInWith;
use timebox_sync::{text, wire::Problem};

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error("{status} {error}")]
    No {
        status: u16,
        error: &'static str,
        message: String,
        last: Option<u64>,
    },
    /// Ours. The text goes to the log and never to the caller.
    #[error("{0}")]
    Broken(String),
}

pub(crate) fn no<T>(status: u16, error: &'static str, message: &str) -> Result<T, Failure> {
    Err(Failure::No {
        status,
        error,
        message: message.into(),
        last: None,
    })
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// Lowercase names.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    fn asked(&self, name: &str) -> Option<String> {
        let mut all = url::form_urlencoded::parse(self.query.as_bytes());
        all.find(|(n, _)| n == name).map(|(_, v)| v.into_owned())
    }

    fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, Failure> {
        serde_json::from_slice(&self.body)
            .or_else(|_| no(400, "bad_request", "TimeBox sync did not understand that."))
    }
}

#[derive(Debug, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub(crate) fn json(status: u16, body: &impl Serialize) -> Self {
        Self {
            status,
            headers: vec![("content-type", "application/json".into())],
            body: serde_json::to_vec(body).unwrap_or_default(),
        }
    }

    pub(crate) fn empty(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }

    pub(crate) fn with(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }
}

pub struct Service {
    pub db: Db,
    /// Our own address, without a slash at the end.
    pub site: String,
    /// CloudFront sends it with every request. Empty when running here.
    pub secret: String,
    pub with: SignInWith,
}

impl Service {
    pub async fn answer(&self, r: &Request, now: i64) -> Response {
        let result = if self.secret.is_empty() || same(r.header("x-tb-origin"), &self.secret) {
            self.route(r, now).await
        } else {
            no(403, "forbidden", "Use the TimeBox sync address.")
        };
        let out = result.unwrap_or_else(|e| match e {
            Failure::No {
                status,
                error,
                message,
                last,
            } => Response::json(
                status,
                &Problem {
                    error: error.into(),
                    message,
                    last,
                },
            ),
            Failure::Broken(text) => {
                // Only the first part of the path: the rest can hold a code.
                let start = r.path.split('/').take(3).collect::<Vec<_>>().join("/");
                eprintln!("failed {} {start}: {text}", r.method);
                let message = "TimeBox sync had a problem. Try again in a minute.".into();
                Response::json(
                    500,
                    &Problem {
                        error: "broken".into(),
                        message,
                        last: None,
                    },
                )
            }
        });
        out.with("cache-control", "no-store".into())
            .with("x-content-type-options", "nosniff".into())
            .with("strict-transport-security", "max-age=31536000".into())
    }

    async fn route(&self, r: &Request, now: i64) -> Result<Response, Failure> {
        if r.path == "/health" {
            return Ok(Response::json(200, &serde_json::json!({ "ok": true })));
        }
        if r.path.starts_with("/v1/") {
            return self.device(r, now).await;
        }
        if r.path == "/signin" || r.path.starts_with("/signin/") {
            return self.sign_in(r, now).await;
        }
        self.oauth(r, now).await
    }

    /// Counts tries from one internet address, which is kept only as a hash that changes daily.
    async fn few(&self, what: &str, r: &Request, most: u64, now: i64) -> Result<(), Failure> {
        let day = now / 86_400;
        // CloudFront writes this one, over whatever was sent. A home has many IPv6 addresses, which
        // start alike.
        let from = match r.header("x-tb-from").parse() {
            Ok(std::net::IpAddr::V6(ip)) => format!("{:x?}", &ip.segments()[..4]),
            _ => r.header("x-tb-from").into(),
        };
        let who = hash(&format!("{day} {from} {}", self.secret));
        let kind = format!("N#{what}#{who}");
        for _ in 0..5 {
            let done = match self.db.get(&kind, "-", now).await? {
                None => {
                    let row = db::Row::new(kind.clone(), "-", &1).until(now + 2 * 86_400);
                    self.db.write(vec![db::Op::Put(row, db::When::New)]).await?
                }
                Some(row) => {
                    let n: u64 = row.read()?;
                    if n >= most {
                        return no(429, "too_many", "Too many tries today. Try again tomorrow.");
                    }
                    self.db.write(vec![row.next(&(n + 1))]).await?
                }
            };
            if done {
                return Ok(());
            }
        }
        no(
            429,
            "too_many",
            "Too many tries at once. Try again in a minute.",
        )
    }
}

pub(crate) fn hash(s: &str) -> String {
    text::encode(&Sha256::digest(s.as_bytes()))
}

/// Compares without giving away how much was right.
pub(crate) fn same(a: &str, b: &str) -> bool {
    hash(a) == hash(b)
}
