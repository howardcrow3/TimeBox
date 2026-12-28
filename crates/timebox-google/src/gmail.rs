//! Gmail over the REST API: reading, and sending a reply.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;

use crate::{Error, Result};

const BASE: &str = "https://gmail.googleapis.com";

fn err(e: impl std::fmt::Display) -> Error {
    Error::Mail(e.to_string())
}

/// The reason and message in a Google API error body. Neither holds mail content.
fn google_error(body: &str) -> (String, String) {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    let reason = e["errors"][0]["reason"]
        .as_str()
        .or_else(|| e["status"].as_str())
        .unwrap_or("unknown");
    let message = e["message"].as_str().unwrap_or("no message");
    (
        reason.chars().take(60).collect(),
        message.chars().take(200).collect(),
    )
}

pub struct Gmail {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Gmail {
    pub fn new(access_token: &str) -> Self {
        Self::with_base(access_token, BASE)
    }

    pub fn with_base(access_token: &str, base: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').into(),
            token: access_token.into(),
        }
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let mut attempt = 0u32;
        loop {
            let resp = self
                .http
                .get(format!("{}{path}", self.base))
                .bearer_auth(&self.token)
                .send()
                .await
                .map_err(err)?;
            let status = resp.status();
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let text = resp.text().await.map_err(err)?;
            if status.as_u16() == 401 {
                return Err(Error::SignedOut);
            }
            if status.is_success() {
                return serde_json::from_str(&text).map_err(err);
            }
            let (reason, message) = google_error(&text);
            // Busy or rate-limited: wait and try again rather than give up the whole mail check.
            let busy = status.as_u16() == 429
                || status.is_server_error()
                || (status.as_u16() == 403
                    && (reason.contains("ate") && reason.contains("imit")
                        || reason.contains("uota")));
            if busy && attempt < 4 {
                let secs = wait.unwrap_or(1 << attempt).min(30);
                tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                attempt += 1;
                continue;
            }
            return Err(err(format!(
                "the server answered {status}: {message} ({reason})"
            )));
        }
    }

    /// Sends one finished email into a conversation and gives back its id. Never tried twice: an
    /// attempt that failed on the way back may have been sent.
    pub async fn send(&self, thread: &str, raw: &[u8]) -> Result<String> {
        let body = serde_json::json!({ "threadId": thread, "raw": URL_SAFE_NO_PAD.encode(raw) });
        let resp = self
            .http
            .post(format!("{}/gmail/v1/users/me/messages/send", self.base))
            .bearer_auth(&self.token)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    err("could not be reached, so nothing was sent")
                } else {
                    err("stopped answering. Look in your Sent mail before you send this again")
                }
            })?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status.as_u16() == 401 {
            return Err(Error::SignedOut);
        }
        if !status.is_success() {
            let (reason, message) = google_error(&text);
            return Err(err(format!("did not send it: {message} ({reason})")));
        }
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok(v["id"].as_str().unwrap_or_default().to_string())
    }

    /// The address of the signed-in mailbox.
    pub async fn address(&self) -> Result<String> {
        let v = self.get("/gmail/v1/users/me/profile").await?;
        v["emailAddress"]
            .as_str()
            .map(str::to_ascii_lowercase)
            .ok_or_else(|| err("no address in the profile"))
    }

    /// Conversations matching a Gmail search, newest first: each id, and a mark that changes whenever
    /// anything in the conversation does.
    pub async fn threads(&self, query: &str, max: usize) -> Result<Vec<(String, String)>> {
        let v = self
            .get(&format!(
                "/gmail/v1/users/me/threads?maxResults={max}&q={}",
                crate::oauth::encode(query)
            ))
            .await?;
        Ok(v["threads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some((
                    t["id"].as_str()?.to_string(),
                    t["historyId"].as_str().unwrap_or_default().to_string(),
                ))
            })
            .collect())
    }

    /// The messages of one conversation, oldest first: id, whether the person sent it, and when in
    /// milliseconds.
    pub async fn messages(&self, thread: &str) -> Result<Vec<(String, bool, i64)>> {
        let v = self
            .get(&format!(
                "/gmail/v1/users/me/threads/{thread}?format=minimal"
            ))
            .await?;
        let label = |m: &Value, name: &str| {
            m["labelIds"]
                .as_array()
                .is_some_and(|l| l.iter().any(|x| x == name))
        };
        Ok(v["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| !label(m, "DRAFT") && !label(m, "TRASH"))
            .filter_map(|m| {
                Some((
                    m["id"].as_str()?.to_string(),
                    label(m, "SENT"),
                    m["internalDate"].as_str()?.parse().ok()?,
                ))
            })
            .collect())
    }

    /// One whole message, as it was sent.
    pub async fn raw(&self, id: &str) -> Result<Vec<u8>> {
        let v = self
            .get(&format!("/gmail/v1/users/me/messages/{id}?format=raw"))
            .await?;
        let raw = v["raw"]
            .as_str()
            .ok_or_else(|| err("the message has no body"))?;
        URL_SAFE_NO_PAD
            .decode(raw.trim_end_matches('='))
            .map_err(err)
    }
}
