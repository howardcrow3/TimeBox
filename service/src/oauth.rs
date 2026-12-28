//! Lets an AI service in: the OAuth that remote MCP servers use, with the approval done in TimeBox
//! instead of with a password. A token carries the only copy of what opens the shared tasks.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use timebox_sync::wire::Connection;
use timebox_sync::{text, Keys, Lockbox};
use url::Url;

use crate::db::{Op, Row, When};
use crate::devices::space;
use crate::{hash, no, same, Failure, Request, Response, Service};

type Result<T> = std::result::Result<T, Failure>;

const APPROVE_SECONDS: i64 = 600;
const CODE_SECONDS: i64 = 60;
const ACCESS_SECONDS: i64 = 3_600;
const REFRESH_SECONDS: i64 = 90 * 86_400;
/// An answer can get lost, so a refresh token still works this long after its first use.
const AGAIN_SECONDS: i64 = 120;
/// Where an answer may go, besides the person's own computer. One line for each AI service.
const SITES: [&str; 2] = ["claude.ai", "claude.com"];

#[derive(Serialize, Deserialize)]
struct App {
    name: String,
    redirects: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Waiting {
    pub name: String,
    pub site: String,
    #[serde(with = "text::key")]
    pub lockbox: [u8; 32],
    client: String,
    redirect: String,
    state: Option<String>,
    challenge: String,
    /// The space and the connection it became.
    pub approved: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Use {
    Code,
    Access,
    Refresh,
}

/// What is kept of a code or token, under its hash. `raw` holds the connection's lockbox, locked with
/// the token itself.
#[derive(Clone, Serialize, Deserialize)]
struct Pass {
    r#use: Use,
    space: String,
    connection: String,
    client: String,
    /// For a code: where it was sent, and the challenge its owner can answer.
    sent: Option<(String, String)>,
    used: bool,
}

/// An AI service that may read and write the shared tasks, for the length of one request.
pub(crate) struct Guest {
    pub space: String,
    pub connection: String,
    pub name: String,
    pub keys: Keys,
}

fn pass_kind(token: &str) -> String {
    format!("P#{}", hash(token))
}

fn pass_key(token: &str) -> [u8; 32] {
    // Not the hash it is stored under.
    Sha256::digest([b"timebox pass".as_slice(), token.as_bytes()].concat()).into()
}

fn make(pass: Pass, lockbox: &Lockbox, until: i64) -> (String, Op) {
    let token = text::encode(&timebox_sync::random::<32>());
    let locked = timebox_sync::lock(&pass_key(&token), b"pass", lockbox.secret());
    let row = Row::new(pass_kind(&token), "-", &pass)
        .raw(locked)
        .until(until);
    (token, Op::Put(row, When::New))
}

fn lockbox(token: &str, row: &Row) -> Result<Lockbox> {
    let open = timebox_sync::open(&pass_key(token), b"pass", &row.raw).ok();
    let secret = open.and_then(|s| s.as_slice().try_into().ok());
    secret
        .map(Lockbox::from_bytes)
        .ok_or_else(|| Failure::Broken("a pass did not open".into()))
}

/// The site an answer goes to, when it is one we allow.
fn site(redirect: &str) -> Option<String> {
    let url = Url::parse(redirect).ok()?;
    let host = url.host_str()?;
    let here = ["localhost", "127.0.0.1", "[::1]"].contains(&host);
    let ok = url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && ((url.scheme() == "http" && here)
            || (url.scheme() == "https" && url.port().is_none() && SITES.contains(&host)));
    ok.then(|| {
        if here {
            "this computer".into()
        } else {
            host.into()
        }
    })
}

/// The same address, or the same one on this computer with another port.
fn matches(known: &str, given: &str) -> bool {
    if known == given {
        return true;
    }
    let plain = |s: &str| {
        let mut url = Url::parse(s).ok().filter(|u| u.scheme() == "http")?;
        url.set_port(None).ok()?;
        Some(url)
    };
    plain(known).is_some_and(|k| Some(k) == plain(given))
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn page(status: u16, title: &str, body: &str, script: bool) -> Response {
    let html = include_str!("page.html")
        .replace("{title}", title)
        .replace("{body}", body);
    let html = html.replace(
        "{script}",
        if script {
            r#"<script src="/oauth/page.js"></script>"#
        } else {
            ""
        },
    );
    let rule = "default-src 'none'; style-src 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";
    Response {
        status,
        headers: vec![],
        body: html.into_bytes(),
    }
    .with("content-type", "text/html; charset=utf-8".into())
    .with("content-security-policy", rule.into())
    .with("referrer-policy", "no-referrer".into())
}

fn sorry(message: &str) -> Response {
    page(
        400,
        "TimeBox could not be connected",
        &format!("<p>{}</p>", escape(message)),
        false,
    )
}

impl Service {
    pub(crate) async fn oauth(&self, r: &Request, now: i64) -> Result<Response> {
        let site = &self.site;
        match (r.method.as_str(), r.path.as_str()) {
            (
                "GET",
                "/.well-known/oauth-protected-resource"
                | "/.well-known/oauth-protected-resource/mcp",
            ) => Ok(Response::json(
                200,
                &json!({
                    "resource": format!("{site}/mcp"),
                    "authorization_servers": [site],
                    "bearer_methods_supported": ["header"],
                    "resource_name": "TimeBox",
                }),
            )),
            ("GET", "/.well-known/oauth-authorization-server") => Ok(Response::json(
                200,
                &json!({
                    "issuer": site,
                    "authorization_endpoint": format!("{site}/oauth/authorize"),
                    "token_endpoint": format!("{site}/oauth/token"),
                    "registration_endpoint": format!("{site}/oauth/register"),
                    "response_types_supported": ["code"],
                    "grant_types_supported": ["authorization_code", "refresh_token"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none"],
                }),
            )),
            ("POST", "/oauth/register") => self.register(r, now).await,
            ("GET", "/oauth/authorize") => self.authorize(r, now).await,
            ("GET", "/oauth/page.js") => Ok(Response {
                status: 200,
                headers: vec![("content-type", "text/javascript".into())],
                body: include_bytes!("page.js").to_vec(),
            }),
            ("GET", "/oauth/status") => self.status(r, now).await,
            ("GET", "/oauth/finish") => self.finish(r, now).await,
            ("POST", "/oauth/token") => self.token(r, now).await,
            ("POST", "/mcp") => {
                match self.guest(r, now).await? {
                    Some(guest) => self.mcp(r, &guest, now).await,
                    None => {
                        let about = format!("Bearer resource_metadata=\"{site}/.well-known/oauth-protected-resource\"");
                        Ok(Response::json(401, &json!({ "error": "invalid_token" }))
                            .with("www-authenticate", about))
                    }
                }
            }
            (_, "/mcp") => Ok(Response::empty(405).with("allow", "POST".into())),
            _ => no(404, "not_found", "There is nothing here."),
        }
    }

    async fn register(&self, r: &Request, now: i64) -> Result<Response> {
        self.few("register", r, 2_000, now).await?;
        let asked: Value = r.json()?;
        let redirects = asked["redirect_uris"].as_array().into_iter().flatten();
        let redirects: Vec<String> = redirects
            .filter_map(|u| u.as_str().map(str::to_string))
            .collect();
        if redirects.is_empty()
            || redirects.len() > 10
            || redirects.iter().any(|u| u.len() > 500 || site(u).is_none())
        {
            return Ok(Response::json(
                400,
                &json!({
                    "error": "invalid_redirect_uri",
                    "error_description": "TimeBox does not know that AI service yet.",
                }),
            ));
        }
        let name: String = asked["client_name"]
            .as_str()
            .unwrap_or("An AI service")
            .chars()
            .take(60)
            .collect();
        let id = text::encode(&timebox_sync::random::<16>());
        let app = App { name, redirects };
        let row = Row::new(format!("C#{id}"), "-", &app).until(now + 2 * REFRESH_SECONDS);
        self.db.write(vec![Op::Put(row, When::New)]).await?;
        Ok(Response::json(
            201,
            &json!({
                "client_id": id,
                "client_id_issued_at": now,
                "client_name": app.name,
                "redirect_uris": app.redirects,
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            }),
        ))
    }

    fn cookie(&self) -> &'static str {
        // Only a browser on https keeps the strict kind.
        if self.site.starts_with("https:") {
            "__Host-timebox"
        } else {
            "timebox"
        }
    }

    async fn authorize(&self, r: &Request, now: i64) -> Result<Response> {
        let ask = |n| r.asked(n).unwrap_or_default();
        let (client, redirect, challenge) =
            (ask("client_id"), ask("redirect_uri"), ask("code_challenge"));
        let Some(row) = self.db.get(&format!("C#{client}"), "-", now).await? else {
            return Ok(sorry("The AI service has to connect again from the start."));
        };
        let app: App = row.read()?;
        let to = site(&redirect).filter(|_| app.redirects.iter().any(|k| matches(k, &redirect)));
        // Never sent on to an address that was not registered.
        let Some(to) = to else {
            return Ok(sorry(
                "The AI service asked to send the answer to an address TimeBox does not know.",
            ));
        };
        if ask("response_type") != "code"
            || ask("code_challenge_method") != "S256"
            || challenge.len() != 43
        {
            return Ok(sorry(
                "The AI service asked in a way TimeBox does not support.",
            ));
        }
        self.few("authorize", r, 200, now).await?;
        let mine = Lockbox::new();
        let code = text::groups(&timebox_sync::random::<5>());
        let waiting = Waiting {
            name: app.name.clone(),
            site: to.clone(),
            lockbox: mine.public(),
            client,
            redirect,
            state: r.asked("state"),
            challenge,
            approved: None,
        };
        let row = Row::new(format!("A#{code}"), "-", &waiting).until(now + APPROVE_SECONDS);
        if !self.db.write(vec![Op::Put(row, When::New)]).await? {
            return Ok(sorry("Please try again."));
        }
        let body = format!(
            "<p><b>{}</b> ({to}) wants to add tasks to TimeBox and read the ones you share with it.</p>\
             <p>In TimeBox, open <b>Connections</b>, choose <b>Connect an AI</b> and type this code:</p>\
             <p class=\"code\">{code}</p>\
             <p id=\"state\" role=\"status\">Waiting for you to approve it in TimeBox. The code works for 10 minutes.</p>\
             <p class=\"quiet\">Did you not start this yourself? Close this page and do not use the code.</p>",
            escape(&app.name)
        );
        let secure = if self.site.starts_with("https:") {
            "; Secure"
        } else {
            ""
        };
        let cookie = format!(
            "{}={code}.{}; Path=/; HttpOnly; SameSite=Lax; Max-Age={APPROVE_SECONDS}{secure}",
            self.cookie(),
            text::encode(mine.secret())
        );
        Ok(page(200, "Connect to TimeBox", &body, true).with("set-cookie", cookie))
    }

    pub(crate) async fn asking(&self, code: &str, now: i64) -> Result<(Row, Waiting)> {
        if let Some(row) = self.db.get(&format!("A#{code}"), "-", now).await? {
            let waiting: Waiting = row.read()?;
            if waiting.approved.is_none() {
                return Ok((row, waiting));
            }
        }
        no(
            404,
            "no_code",
            "That code is not right, or it is more than 10 minutes old.",
        )
    }

    /// What the browser that opened the page is waiting for, and the lockbox only it has.
    async fn mine(&self, r: &Request, now: i64) -> Result<Option<(Row, Waiting, Lockbox)>> {
        let found = r.header("cookie").split(';').find_map(|c| {
            let (name, value) = c.trim().split_once('=')?;
            let (code, secret) = value.split_once('.').filter(|_| name == self.cookie())?;
            let secret: [u8; 32] = text::decode(secret).ok()?.try_into().ok()?;
            Some((code.to_string(), Lockbox::from_bytes(secret)))
        });
        let Some((code, mine)) = found else {
            return Ok(None);
        };
        let Some(row) = self.db.get(&format!("A#{code}"), "-", now).await? else {
            return Ok(None);
        };
        let waiting: Waiting = row.read()?;
        Ok((waiting.lockbox == mine.public()).then_some((row, waiting, mine)))
    }

    async fn status(&self, r: &Request, now: i64) -> Result<Response> {
        let state = match self.mine(r, now).await? {
            None => "gone",
            Some((_, w, _)) if w.approved.is_some() => "approved",
            Some(_) => "waiting",
        };
        Ok(Response::json(200, &json!({ "state": state })))
    }

    async fn finish(&self, r: &Request, now: i64) -> Result<Response> {
        let Some((row, waiting, mine)) = self.mine(r, now).await? else {
            return Ok(sorry(
                "That took too long. Connect again from the AI service.",
            ));
        };
        let Some((space, connection)) = waiting.approved else {
            return Ok(sorry("It is not approved in TimeBox yet."));
        };
        let pass = Pass {
            r#use: Use::Code,
            space,
            connection,
            client: waiting.client,
            sent: Some((waiting.redirect.clone(), waiting.challenge)),
            used: false,
        };
        let (code, op) = make(pass, &mine, now + CODE_SECONDS);
        if !self
            .db
            .write(vec![Op::Delete(row.kind, row.key), op])
            .await?
        {
            return Ok(sorry(
                "That was already used. Connect again from the AI service.",
            ));
        }
        let mut to = Url::parse(&waiting.redirect).map_err(|e| Failure::Broken(e.to_string()))?;
        to.query_pairs_mut().append_pair("code", &code);
        if let Some(state) = waiting.state {
            to.query_pairs_mut().append_pair("state", &state);
        }
        let cookie = format!("{}=; Path=/; Max-Age=0", self.cookie());
        Ok(Response::empty(302)
            .with("location", to.into())
            .with("set-cookie", cookie))
    }

    async fn token(&self, r: &Request, now: i64) -> Result<Response> {
        let form: std::collections::HashMap<String, String> =
            url::form_urlencoded::parse(&r.body).into_owned().collect();
        let ask = |n: &str| form.get(n).cloned().unwrap_or_default();
        let refuse = |error: &str| Ok(Response::json(400, &json!({ "error": error })));
        let (token, wanted) = match ask("grant_type").as_str() {
            "authorization_code" => (ask("code"), Use::Code),
            "refresh_token" => (ask("refresh_token"), Use::Refresh),
            _ => return refuse("unsupported_grant_type"),
        };
        let Some(row) = self.db.get(&pass_kind(&token), "-", now).await? else {
            return refuse("invalid_grant");
        };
        let mut pass: Pass = row.read()?;
        if pass.r#use != wanted || pass.client != ask("client_id") {
            return refuse("invalid_grant");
        }
        if let Some((redirect, challenge)) = pass.sent.take() {
            let answer = text::encode(&Sha256::digest(ask("code_verifier").as_bytes()));
            if ask("redirect_uri") != redirect || !same(&answer, &challenge) {
                return refuse("invalid_grant");
            }
        }
        if self.connection(&pass, now).await?.is_none() {
            return refuse("invalid_grant");
        }
        let mine = lockbox(&token, &row)?;
        let fresh = |r#use, seconds| {
            make(
                Pass {
                    r#use,
                    used: false,
                    ..pass.clone()
                },
                &mine,
                now + seconds,
            )
        };
        let (access, one) = fresh(Use::Access, ACCESS_SECONDS);
        let (refresh, two) = fresh(Use::Refresh, REFRESH_SECONDS);
        let mut ops = vec![one, two];
        if wanted == Use::Code {
            ops.push(Op::Delete(row.kind, row.key));
        } else if !pass.used {
            let old = Pass {
                used: true,
                ..pass.clone()
            };
            ops.push(row.until(now + AGAIN_SECONDS).next(&old));
        }
        if !self.db.write(ops).await? {
            // Two at once: the other one won, and asking again works.
            return if wanted == Use::Code {
                refuse("invalid_grant")
            } else {
                Ok(Response::empty(503))
            };
        }
        Ok(Response::json(
            200,
            &json!({
                "access_token": access,
                "token_type": "Bearer",
                "expires_in": ACCESS_SECONDS,
                "refresh_token": refresh,
            }),
        ))
    }

    async fn connection(&self, pass: &Pass, now: i64) -> Result<Option<Connection>> {
        let row = self
            .db
            .get(&space(&pass.space), &format!("ai#{}", pass.connection), now)
            .await?;
        row.map(|r| r.read()).transpose()
    }

    async fn guest(&self, r: &Request, now: i64) -> Result<Option<Guest>> {
        let Some(token) = r.header("authorization").strip_prefix("Bearer ") else {
            return Ok(None);
        };
        let Some(row) = self.db.get(&pass_kind(token), "-", now).await? else {
            return Ok(None);
        };
        let pass: Pass = row.read()?;
        if pass.r#use != Use::Access {
            return Ok(None);
        }
        let Some(connection) = self.connection(&pass, now).await? else {
            return Ok(None);
        };
        let key = format!("keyring#{}", pass.connection);
        let Some(keyring) = self.db.get(&space(&pass.space), &key, now).await? else {
            return Ok(None);
        };
        let keys = Keys::unlock(&lockbox(token, &row)?, &keyring.raw);
        let keys = keys.map_err(|e| Failure::Broken(format!("a connection's keys: {e}")))?;
        Ok(Some(Guest {
            space: pass.space,
            connection: pass.connection,
            name: connection.name,
            keys,
        }))
    }
}
