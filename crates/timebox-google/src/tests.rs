use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::oauth::{decode, encode, pkce, query_param, GMAIL_READONLY};
use crate::{fetch, Error, Gmail, OAuthClient};

const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

async fn keep<T>(t: T) -> std::result::Result<T, String> {
    Ok(t)
}

/// A one-route-at-a-time HTTP server: `routes` maps a path prefix to (status, body). Returns the
/// base URL and the log of request lines and bodies.
async fn http(routes: Vec<(&'static str, u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(vec![]));
    let log2 = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            let log = log2.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let mut n = 0;
                loop {
                    let k = sock.read(&mut buf[n..]).await.unwrap_or(0);
                    if k == 0 {
                        break;
                    }
                    n += k;
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    if let Some(h) = text.find("\r\n\r\n") {
                        let len = text[..h]
                            .to_ascii_lowercase()
                            .split("content-length:")
                            .nth(1)
                            .and_then(|r| r.split("\r\n").next())
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if n >= h + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                let line = text.lines().next().unwrap_or("").to_string();
                let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(format!("{line} || {body}"));
                let path = line.split_whitespace().nth(1).unwrap_or("");
                let (status, out) = routes
                    .iter()
                    .find(|r| path.starts_with(r.0))
                    .map_or((404, "{}".to_string()), |r| (r.1, r.2.clone()));
                let resp = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    (base, log)
}

#[test]
fn pkce_matches_the_rfc_example() {
    use sha2::{Digest, Sha256};
    let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    let p = pkce().unwrap();
    assert!(p.verifier.len() >= 43);
    assert_ne!(p.verifier, pkce().unwrap().verifier);
}

#[test]
fn escaping_round_trips() {
    let s = "a b&c=d/é?";
    assert_eq!(decode(&encode(s)), s);
    assert_eq!(
        query_param("code=4%2F0A&state=x", "code").as_deref(),
        Some("4/0A")
    );
    assert_eq!(decode("100%"), "100%");
    assert_eq!(decode("%zz"), "%zz");
}

#[test]
fn the_sign_in_address_asks_only_for_what_it_needs() {
    let c = OAuthClient::google("id.apps.googleusercontent.com", None);
    let u = c.authorization_url(
        "http://127.0.0.1:5000",
        "CH",
        "ST",
        &["openid", "email", GMAIL_READONLY],
    );
    assert!(u.contains("code_challenge=CH") && u.contains("code_challenge_method=S256"));
    assert!(
        u.contains("gmail.readonly") && !u.contains("gmail.send") && !u.contains("mail.google.com")
    );
    assert!(u.contains("access_type=offline"));
}

fn id_token(email: &str) -> String {
    let payload = URL_SAFE_NO_PAD.encode(format!("{{\"email\":\"{email}\"}}"));
    format!("h.{payload}.s")
}

#[tokio::test]
async fn the_whole_sign_in_flow_gets_tokens_and_the_address() {
    let reply = format!("{{\"access_token\":\"AT\",\"refresh_token\":\"RT\",\"expires_in\":3600,\"scope\":\"openid email {GMAIL_READONLY}\",\"id_token\":\"{}\"}}", id_token("Me@Gmail.com"));
    let (base, log) = http(vec![("/token", 200, reply)]).await;
    let mut c = OAuthClient::google("cid", Some("secret"));
    c.token_url = format!("{base}/token");
    let t = c
        .sign_in(
            &["openid", "email", GMAIL_READONLY],
            |url| {
                let url = url.to_string();
                tokio::spawn(async move {
                    let redirect = decode(
                        &query_param(url.split_once('?').unwrap().1, "redirect_uri").unwrap(),
                    );
                    let state = query_param(url.split_once('?').unwrap().1, "state").unwrap();
                    // A stray request with the wrong state is ignored.
                    let _ = reqwest::get(format!("{redirect}/?code=evil&state=nope")).await;
                    let page = reqwest::get(format!("{redirect}/?code=GOOD%2F1&state={state}"))
                        .await
                        .unwrap()
                        .text()
                        .await
                        .unwrap();
                    assert!(page.contains("Google is connected"), "{page}");
                });
            },
            &Notify::new(),
            WAIT,
            keep,
        )
        .await
        .unwrap();
    assert_eq!(t.access_token, "AT");
    assert_eq!(t.refresh_token.as_deref(), Some("RT"));
    assert_eq!(t.email.as_deref(), Some("me@gmail.com"));
    assert!(t.scopes.iter().any(|s| s == GMAIL_READONLY));
    let sent = log.lock().unwrap().join("\n");
    assert!(
        sent.contains("code=GOOD%2F1")
            && sent.contains("code_verifier=")
            && sent.contains("client_secret=secret")
    );
    assert!(!sent.contains("evil"));
}

#[tokio::test]
async fn refusing_access_is_reported_plainly() {
    let (base, _) = http(vec![]).await;
    let mut c = OAuthClient::google("cid", None);
    c.token_url = format!("{base}/token");
    let e = c
        .sign_in(
            &["openid"],
            |url| {
                let url = url.to_string();
                tokio::spawn(async move {
                    let q = url.split_once('?').unwrap().1.to_string();
                    let redirect = decode(&query_param(&q, "redirect_uri").unwrap());
                    let state = query_param(&q, "state").unwrap();
                    let page =
                        reqwest::get(format!("{redirect}/?error=access_denied&state={state}"))
                            .await
                            .unwrap()
                            .text()
                            .await
                            .unwrap();
                    assert!(page.contains("Access was not granted"), "{page}");
                });
            },
            &Notify::new(),
            WAIT,
            keep,
        )
        .await
        .unwrap_err();
    assert!(
        e.to_string().contains("you chose not to allow access"),
        "{e}"
    );
}

#[tokio::test]
async fn refreshing_returns_a_new_access_token() {
    let (base, log) = http(vec![(
        "/token",
        200,
        "{\"access_token\":\"NEW\",\"expires_in\":3599,\"scope\":\"openid a/b\"}".into(),
    )])
    .await;
    let mut c = OAuthClient::google("cid", None);
    c.token_url = format!("{base}/token");
    assert_eq!(
        c.refresh("RT").await.unwrap(),
        ("NEW".into(), vec!["openid".into(), "a/b".into()])
    );
    assert!(log.lock().unwrap()[0].contains("grant_type=refresh_token"));
    let (base, _) = http(vec![("/token", 400, "{\"error\":\"invalid_grant\",\"error_description\":\"Token has been expired or revoked.\"}".into())]).await;
    c.token_url = format!("{base}/token");
    assert!(matches!(c.refresh("RT").await, Err(Error::SignedOut)));
}

#[tokio::test]
async fn closing_the_browser_does_not_trap_the_app_in_waiting() {
    use std::time::Duration;
    let c = OAuthClient::google("cid", None);
    // Nobody ever comes back: the wait ends by itself.
    let cancel = Notify::new();
    let e = c
        .sign_in(
            &["openid"],
            |_| {},
            &cancel,
            Duration::from_millis(150),
            keep,
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("timed out") && e.contains("Try again"), "{e}");

    // The person presses Cancel: it ends at once, long before the timeout.
    let cancel = Arc::new(Notify::new());
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        c2.notify_one();
    });
    let started = std::time::Instant::now();
    let e = c
        .sign_in(&["openid"], |_| {}, &cancel, Duration::from_secs(60), keep)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("cancelled"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(5));

    // A cancel pressed just before the wait starts is not lost.
    cancel.notify_one();
    assert!(c
        .sign_in(&["openid"], |_| {}, &cancel, Duration::from_secs(60), keep)
        .await
        .is_err());

    // After all that, a fresh sign-in still completes.
    let reply = format!("{{\"access_token\":\"AT\",\"refresh_token\":\"RT\",\"expires_in\":3600,\"scope\":\"openid {GMAIL_READONLY}\",\"id_token\":\"{}\"}}", id_token("me@gmail.com"));
    let (base, _) = http(vec![("/token", 200, reply)]).await;
    let mut c = OAuthClient::google("cid", None);
    c.token_url = format!("{base}/token");
    let t = c
        .sign_in(
            &["openid"],
            |url| {
                let url = url.to_string();
                tokio::spawn(async move {
                    let q = url.split_once('?').unwrap().1.to_string();
                    let redirect = decode(&query_param(&q, "redirect_uri").unwrap());
                    let state = query_param(&q, "state").unwrap();
                    let _ = reqwest::get(format!("{redirect}/?code=C&state={state}")).await;
                });
            },
            &Notify::new(),
            Duration::from_secs(30),
            keep,
        )
        .await
        .unwrap();
    assert_eq!(t.email.as_deref(), Some("me@gmail.com"));
}

#[tokio::test]
async fn signing_out_revokes_the_token_with_google() {
    let (base, log) = http(vec![("/revoke", 200, "{}".into())]).await;
    let mut c = OAuthClient::google("cid", None);
    c.revoke_url = format!("{base}/revoke");
    c.revoke("rt/1").await.unwrap();
    assert!(
        log.lock().unwrap().join("\n").contains("POST /revoke")
            && log.lock().unwrap().join("\n").contains("token=rt%2F1")
    );

    // A token Google already forgot is fine; any other failure is reported.
    let (base, _) = http(vec![(
        "/revoke",
        400,
        "{\"error\":\"invalid_token\"}".into(),
    )])
    .await;
    c.revoke_url = format!("{base}/revoke");
    c.revoke("old").await.unwrap();
    let (base, _) = http(vec![("/revoke", 500, "{}".into())]).await;
    c.revoke_url = format!("{base}/revoke");
    assert!(c.revoke("x").await.is_err());
}

#[test]
fn result_pages_are_self_contained() {
    for page in [
        include_str!("pages/oauth_done.html"),
        include_str!("pages/oauth_denied.html"),
        include_str!("pages/oauth_error.html"),
    ] {
        assert!(!page.contains("http://") && !page.contains("https://"));
        assert!(!page.contains("<script") && !page.contains("<link"));
    }
}

#[tokio::test]
async fn an_app_that_cannot_save_the_sign_in_does_not_say_connected() {
    let (base, _) = http(vec![("/token", 200, "{\"access_token\":\"AT\"}".into())]).await;
    let mut c = OAuthClient::google("cid", None);
    c.token_url = format!("{base}/token");
    let (tell, told) = tokio::sync::oneshot::channel();
    let e = c
        .sign_in(
            &["openid"],
            |url| {
                let q = url.split_once('?').unwrap().1.to_string();
                tokio::spawn(async move {
                    let redirect = query_param(&q, "redirect_uri").unwrap();
                    let state = query_param(&q, "state").unwrap();
                    let r = reqwest::get(format!("{redirect}/?code=C&state={state}"))
                        .await
                        .unwrap();
                    let _ = tell.send(r.text().await.unwrap());
                });
            },
            &Notify::new(),
            WAIT,
            |_| async { Err::<(), _>("no <keychain>".to_string()) },
        )
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "no <keychain>");
    assert!(told.await.unwrap().contains("no &lt;keychain&gt;"));
}

#[tokio::test]
async fn only_starred_conversations_that_changed_are_read() {
    let raw = |from: &str, body: &str| {
        let m = format!("From: {from}\r\nSubject: Your order\r\n\r\n{body}");
        format!("{{\"raw\":\"{}\"}}", URL_SAFE_NO_PAD.encode(m))
    };
    let (base, log) = http(vec![
        ("/gmail/v1/users/me/threads?maxResults=50&q=is%3Astarred", 200, r#"{"threads":[{"id":"t1","historyId":"5"},{"id":"t2","historyId":"9"}]}"#.into()),
        ("/gmail/v1/users/me/threads/t1", 200, r#"{"messages":[{"id":"m1","labelIds":["STARRED"],"internalDate":"10"},{"id":"m2","labelIds":["SENT"],"internalDate":"20"},{"id":"m3","labelIds":["DRAFT"],"internalDate":"30"}]}"#.into()),
        ("/gmail/v1/users/me/messages/m1", 200, raw("Dana <d@example.com>", "Can you confirm?")),
        ("/gmail/v1/users/me/messages/m2", 200, raw("me@example.com", "Yes")),
    ])
    .await;
    let seen = std::collections::HashMap::from([("t2".to_string(), "9".to_string())]);
    let got = fetch(&Gmail::with_base("T", &base), crate::STARRED, &seen)
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].subject.as_str(), got[0].mark.as_str()),
        ("Your order", "5")
    );
    let lines: Vec<_> = got[0]
        .messages
        .iter()
        .map(|m| (m.name.as_str(), m.mine, m.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("Dana", false, "Can you confirm?"),
            ("me@example.com", true, "Yes")
        ]
    );
    let asked = log.lock().unwrap().join("\n");
    assert!(!asked.contains("threads/t2") && !asked.contains("messages/m3"));
}

#[tokio::test]
async fn a_mailbox_that_was_signed_out_says_so() {
    let (base, _) = http(vec![("/gmail", 401, "{}".into())]).await;
    let e = Gmail::with_base("T", &base).threads("is:starred", 1).await;
    assert!(matches!(e, Err(Error::SignedOut)));
}

#[tokio::test]
async fn a_reply_goes_to_whoever_wrote_last_and_stays_in_the_conversation() {
    let m = "From: Dana <d@example.com>\r\nReply-To: Orders <orders@example.com>\r\nSubject: Your order\r\nMessage-ID: <2@x>\r\nReferences: <1@x>\r\n\r\nWhich one?";
    let (base, log) = http(vec![
        ("/gmail/v1/users/me/threads/t1", 200, r#"{"messages":[{"id":"m1","labelIds":[],"internalDate":"10"},{"id":"m2","labelIds":["SENT"],"internalDate":"20"}]}"#.into()),
        ("/gmail/v1/users/me/messages/m1", 200, format!("{{\"raw\":\"{}\"}}", URL_SAFE_NO_PAD.encode(m))),
        ("/gmail/v1/users/me/messages/send", 200, r#"{"id":"m3"}"#.into()),
    ])
    .await;
    let gmail = Gmail::with_base("T", &base);
    let letter = crate::Letter::answering(&gmail, "t1").await.unwrap();
    assert_eq!(letter.to.len(), 1);
    assert_eq!(letter.to[0].address, "orders@example.com");
    let id = letter.send(&gmail, "The blue one.\n\nCafé at 9?").await;
    assert_eq!(id.unwrap(), "m3");
    let log = log.lock().unwrap();
    let sent: Vec<_> = log.iter().filter(|l| l.starts_with("POST")).collect();
    assert_eq!(sent.len(), 1);
    let body: serde_json::Value =
        serde_json::from_str(sent[0].split_once(" || ").unwrap().1).unwrap();
    assert_eq!(body["threadId"], "t1");
    let raw = URL_SAFE_NO_PAD
        .decode(body["raw"].as_str().unwrap())
        .unwrap();
    let mail = mail_parser::MessageParser::default().parse(&raw).unwrap();
    assert_eq!(mail.subject(), Some("Re: Your order"));
    assert_eq!(mail.in_reply_to().as_text(), Some("2@x"));
    assert_eq!(mail.references().as_text_list().unwrap(), ["1@x", "2@x"]);
    assert_eq!(
        mail.body_text(0).unwrap().replace("\r\n", "\n").trim_end(),
        "The blue one.\n\nCafé at 9?"
    );
}

#[tokio::test]
async fn a_reply_gmail_refuses_is_not_tried_again() {
    let (base, log) = http(vec![("/gmail", 503, "{}".into())]).await;
    let e = Gmail::with_base("T", &base).send("t1", b"x").await;
    assert!(e.unwrap_err().to_string().contains("did not send it"));
    assert_eq!(log.lock().unwrap().len(), 1);
}
