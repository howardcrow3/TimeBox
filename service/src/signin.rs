//! Signing in with Apple or Google, which only says which devices belong together. The browser brings a
//! token signed by Apple or Google, and TimeBox gets a code for it that only the app that started can
//! use. No key of ours is needed for that, and nothing is asked of Apple or Google but who this is.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use aws_lc_rs::signature::{RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use timebox_sync::text;
use timebox_sync::wire::{Account, Ask, Asks, SignIn, SignedIn, Told, Ways};
use timebox_sync::Answer;
use url::Url;

use crate::db::{Op, Row, When};
use crate::devices::{space, Head, Member};
use crate::{hash, no, same, Failure, Request, Response, Service};

type Result<T> = std::result::Result<T, Failure>;

/// Where the app on a phone gets the browser's answer. A computer uses a port of its own.
const APP: &str = "studio.turtlebox.timebox://signin";
const BROWSER_SECONDS: i64 = 900;
const CODE_SECONDS: i64 = 120;
/// From signing in to turning sync on or asking to be let in.
const SIGNED_IN_SECONDS: i64 = 3_600;
const ASK_SECONDS: i64 = 600;
const MOST_ASKS: usize = 5;
/// How far Apple's or Google's clock may be off.
const CLOCK: i64 = 120;
/// Before asking for their keys again because of a key nobody knows.
const KEYS_AGAIN: i64 = 60;
const NOT_ASKED: &str = "This device is not waiting to be let in any more. Sign in again.";
const NOT_SIGNED_IN: &str = "Sign in again. That took too long.";

pub struct Way {
    name: &'static str,
    client: String,
    /// Who signs the tokens.
    issuers: Vec<String>,
    page: String,
    keys: String,
    /// The rest of the page's address.
    wants: &'static str,
}

/// The accounts a person can sign in with, and the public keys of who runs them.
#[derive(Default)]
pub struct SignInWith {
    ways: Vec<Way>,
    http: reqwest::Client,
    known: Mutex<HashMap<String, (i64, Vec<Key>)>>,
}

#[derive(Clone, Deserialize)]
struct Key {
    kid: String,
    #[serde(default)]
    n: String,
    #[serde(default)]
    e: String,
}

#[derive(Deserialize)]
struct Keys {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    exp: i64,
    iat: i64,
    nonce: Option<String>,
    email: Option<String>,
}

/// A person who is at Apple's or Google's page.
#[derive(Serialize, Deserialize)]
struct Away {
    way: String,
    back: String,
    challenge: String,
    state: String,
    nonce: String,
}

/// A person who is back, before the app has said that it was the one who sent them.
#[derive(Serialize, Deserialize)]
struct Back {
    person: Person,
    challenge: String,
}

/// The email address is kept locked with the code, which is not kept, so no backup can show it.
fn email_key(code: &str) -> [u8; 32] {
    Sha256::digest([b"timebox email".as_slice(), code.as_bytes()].concat()).into()
}

/// An account, by a hash that only Apple's or Google's number for this person gives.
#[derive(Clone, Serialize, Deserialize)]
struct Person {
    way: String,
    id: String,
}

impl Person {
    fn kind(&self) -> String {
        format!("A#{}", self.id)
    }

    /// Kept with the space, so that ending sync also ends this.
    fn key(&self) -> String {
        format!("account#{}#{}", self.way, self.id)
    }
}

/// A device that signed in and is not in yet.
#[derive(Serialize, Deserialize)]
struct Visitor {
    person: Person,
    /// Where it asked to be let in.
    asked: Option<String>,
}

fn visitor(device: &str) -> String {
    format!("V#{device}")
}

fn asks(space: &str) -> String {
    format!("Q#{space}")
}

impl SignInWith {
    pub fn new(google: Option<String>, apple: Option<String>, stand_in: Option<String>) -> Self {
        let google = google.map(|client| Way {
            name: "google",
            client,
            issuers: vec![
                "https://accounts.google.com".into(),
                "accounts.google.com".into(),
            ],
            page: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            keys: "https://www.googleapis.com/oauth2/v3/certs".into(),
            wants: "response_type=id_token&scope=openid%20email&prompt=select_account",
        });
        let apple = apple.map(|client| Way {
            name: "apple",
            client,
            issuers: vec!["https://appleid.apple.com".into()],
            page: "https://appleid.apple.com/auth/authorize".into(),
            keys: "https://appleid.apple.com/auth/keys".into(),
            wants: "response_type=code%20id_token",
        });
        let mut ways: Vec<Way> = google.into_iter().chain(apple).collect();
        for w in ways.iter_mut() {
            if let Some(site) = &stand_in {
                w.issuers = vec![site.clone()];
                w.page = format!("{site}/{}/page", w.name);
                w.keys = format!("{site}/{}/keys", w.name);
            }
        }
        Self {
            ways,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
            known: Mutex::default(),
        }
    }

    fn way(&self, name: &str) -> Option<&Way> {
        self.ways.iter().find(|w| w.name == name)
    }

    async fn key(&self, way: &Way, kid: &str, now: i64) -> Result<Option<Key>> {
        let find = |keys: &[Key]| keys.iter().find(|k| k.kid == kid).cloned();
        let known = || self.known.lock().unwrap_or_else(|e| e.into_inner());
        let kept = known().get(way.name).map(|(at, keys)| (*at, find(keys)));
        if let Some((at, key)) = kept {
            // A day, so that a key they took back stops working.
            if key.is_some() && now - at < 86_400 || now - at < KEYS_AGAIN {
                return Ok(key);
            }
        }
        let broken = |e: reqwest::Error| Failure::Broken(format!("keys of {}: {e}", way.name));
        let got = self.http.get(&way.keys).send().await.map_err(broken)?;
        let got = got.error_for_status().map_err(broken)?;
        let got: Keys = got.json().await.map_err(broken)?;
        let key = find(&got.keys);
        known().insert(way.name.into(), (now, got.keys));
        Ok(key)
    }

    /// Who a token is about, when everything about it is right.
    async fn check(&self, way: &Way, token: &str, nonce: &str, now: i64) -> Result<Option<Claims>> {
        let parts: Vec<&str> = token.split('.').collect();
        let [head, body, sign] = parts[..] else {
            return Ok(None);
        };
        let bytes = |s: &str| text::decode(s).ok();
        let read = || -> Option<(Header, Claims, Vec<u8>)> {
            Some((
                serde_json::from_slice(&bytes(head)?).ok()?,
                serde_json::from_slice(&bytes(body)?).ok()?,
                bytes(sign)?,
            ))
        };
        let Some((header, claims, sign)) = read() else {
            return Ok(None);
        };
        if header.alg != "RS256" {
            return Ok(None);
        }
        let Some(key) = self.key(way, &header.kid, now).await? else {
            return Ok(None);
        };
        let (Some(n), Some(e)) = (bytes(&key.n), bytes(&key.e)) else {
            return Ok(None);
        };
        let signed = format!("{head}.{body}");
        let real = RsaPublicKeyComponents { n: &n, e: &e }
            .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &sign)
            .is_ok();
        let right = real
            && way.issuers.contains(&claims.iss)
            && claims.aud == way.client
            && claims.exp > now - CLOCK
            && claims.iat < now + CLOCK
            && !claims.sub.is_empty()
            && claims.nonce.as_deref().is_some_and(|n| same(n, nonce));
        Ok(right.then_some(claims))
    }
}

/// Only to the app that asked: on this computer, or by a name that only the app has on a phone.
fn may_go_to(back: &str) -> bool {
    if back == APP {
        return true;
    }
    let Ok(url) = Url::parse(back) else {
        return false;
    };
    url.port()
        .is_some_and(|port| back == format!("http://127.0.0.1:{port}"))
}

fn go(status: u16, to: &str) -> Response {
    Response::empty(status)
        .with("location", to.into())
        .with("referrer-policy", "no-referrer".into())
}

fn plain(s: &str, most: usize) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (16..=most).contains(&s.len()) && s.chars().all(ok)
}

impl Service {
    pub(crate) async fn sign_in(&self, r: &Request, now: i64) -> Result<Response> {
        let parts: Vec<&str> = r.path.split('/').skip(2).collect();
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", []) => Ok(Response::json(
                200,
                &Ways {
                    apple: self.with.way("apple").is_some(),
                    google: self.with.way("google").is_some(),
                },
            )),
            ("GET", [way]) => self.send_away(r, way, now).await,
            ("POST", [way, "back"]) => self.welcome_back(r, way, now).await,
            _ => no(404, "not_found", "There is nothing here."),
        }
    }

    async fn send_away(&self, r: &Request, way: &str, now: i64) -> Result<Response> {
        let Some(with) = self.with.way(way) else {
            return no(404, "not_found", "TimeBox can't sign in that way yet.");
        };
        let get = |name| r.asked(name).unwrap_or_default();
        let away = Away {
            way: way.into(),
            back: get("back"),
            challenge: get("challenge"),
            state: get("state"),
            nonce: text::encode(&timebox_sync::random::<32>()),
        };
        if !may_go_to(&away.back) || away.challenge.len() != 43 || !plain(&away.state, 100) {
            return Ok(crate::oauth::sorry(
                "Start again from TimeBox, with the button there.",
            ));
        }
        self.few("signin", r, 200, now).await?;
        let state = text::encode(&timebox_sync::random::<32>());
        let row = Row::new(format!("I#{}", hash(&state)), "-", &away).until(now + BROWSER_SECONDS);
        self.db.write(vec![Op::Put(row, When::New)]).await?;
        let mut to = Url::parse(&format!("{}?{}", with.page, with.wants))
            .map_err(|e| Failure::Broken(e.to_string()))?;
        to.query_pairs_mut()
            .append_pair("client_id", &with.client)
            .append_pair("redirect_uri", &format!("{}/signin/{way}/back", self.site))
            .append_pair("response_mode", "form_post")
            .append_pair("nonce", &away.nonce)
            .append_pair("state", &state);
        Ok(go(302, to.as_str()))
    }

    async fn welcome_back(&self, r: &Request, way: &str, now: i64) -> Result<Response> {
        let form: HashMap<String, String> =
            url::form_urlencoded::parse(&r.body).into_owned().collect();
        let get = |name: &str| form.get(name).map_or("", String::as_str);
        let kind = format!("I#{}", hash(get("state")));
        let late = "That took too long. Go back to TimeBox and sign in again.";
        let Some(row) = self.db.get(&kind, "-", now).await? else {
            return Ok(crate::oauth::sorry(late));
        };
        let away: Away = row.read()?;
        let with = self.with.way(way).filter(|_| away.way == way);
        // Each trip counts once.
        if with.is_none() || !self.db.write(vec![Op::Delete(kind, "-".into())]).await? {
            return Ok(crate::oauth::sorry(late));
        }
        let answer = |what: &str, value: &str| {
            let (back, state) = (&away.back, &away.state);
            go(303, &format!("{back}?{what}={value}&state={state}"))
        };
        if !get("error").is_empty() {
            // Apple's word for it is another one than Google's.
            let left = get("error").contains("cancel") || get("error") == "access_denied";
            let why = if left { "access_denied" } else { "failed" };
            return Ok(answer("error", why));
        }
        let claims = match with {
            Some(w) => {
                self.with
                    .check(w, get("id_token"), &away.nonce, now)
                    .await?
            }
            None => None,
        };
        let Some(claims) = claims else {
            return Ok(answer("error", "failed"));
        };
        let code = text::encode(&timebox_sync::random::<32>());
        let back = Back {
            person: Person {
                way: way.into(),
                id: hash(&format!("timebox account\n{way}\n{}", claims.sub)),
            },
            challenge: away.challenge.clone(),
        };
        let email = claims.email.unwrap_or_default();
        let row = Row::new(format!("B#{}", hash(&code)), "-", &back)
            .raw(timebox_sync::lock(
                &email_key(&code),
                b"email",
                email.as_bytes(),
            ))
            .until(now + CODE_SECONDS);
        self.db.write(vec![Op::Put(row, When::New)]).await?;
        Ok(answer("code", &code))
    }

    /// Where an account leads, if that is still there.
    async fn led(&self, person: &Person, now: i64) -> Result<(Option<Row>, Option<String>)> {
        let Some(row) = self.db.get(&person.kind(), "-", now).await? else {
            return Ok((None, None));
        };
        let to: String = row.read()?;
        let there = self.db.get(&space(&to), "meta", now).await?.is_some();
        Ok((Some(row), there.then_some(to)))
    }

    fn lead(person: &Person, was: Option<Row>, to: &str) -> [Op; 2] {
        let row = match was {
            Some(row) => row.next(&to),
            None => Op::Put(Row::new(person.kind(), "-", &to), When::New),
        };
        let kept = Row::new(space(to), person.key(), &());
        [row, Op::Put(kept, When::Always)]
    }

    pub(crate) async fn signed_in(
        &self,
        r: &Request,
        id: &str,
        me: Option<&Member>,
        now: i64,
    ) -> Result<Response> {
        let given: SignIn = r.json()?;
        let kind = format!("B#{}", hash(&given.code));
        let Some(row) = self.db.get(&kind, "-", now).await? else {
            return no(403, "signed_out", NOT_SIGNED_IN);
        };
        let back: Back = row.read()?;
        let made = text::encode(&Sha256::digest(given.verifier.as_bytes()));
        if !same(&made, &back.challenge) {
            return no(403, "signed_out", NOT_SIGNED_IN);
        }
        let person = back.person;
        let (was, led) = self.led(&person, now).await?;
        let mut ops = vec![Op::Delete(kind, "-".into())];
        let account = match (me, led) {
            (Some(me), Some(to)) if to != me.space => {
                return no(
                    409,
                    "other",
                    "That account already syncs other devices. To join them, turn sync off on this one first, then sign in.",
                )
            }
            (Some(_), Some(_)) => Account::Here,
            (Some(me), None) => {
                ops.extend(Self::lead(&person, was, &me.space));
                Account::Here
            }
            (None, led) => {
                let new = Visitor {
                    person,
                    asked: None,
                };
                let row = Row::new(visitor(id), "-", &new).until(now + SIGNED_IN_SECONDS);
                ops.push(Op::Put(row, When::Always));
                if led.is_some() {
                    Account::Syncing
                } else {
                    Account::New
                }
            }
        };
        if !self.db.write(ops).await? {
            return no(403, "signed_out", NOT_SIGNED_IN);
        }
        let email = timebox_sync::open(&email_key(&given.code), b"email", &row.raw).ok();
        let email = email.and_then(|e| String::from_utf8(e.to_vec()).ok());
        let email = email.filter(|e| !e.is_empty());
        Ok(Response::json(200, &SignedIn { email, account }))
    }

    async fn visitor(&self, id: &str, now: i64) -> Result<Option<(Row, Visitor)>> {
        match self.db.get(&visitor(id), "-", now).await? {
            Some(row) => {
                let v = row.read()?;
                Ok(Some((row, v)))
            }
            None => Ok(None),
        }
    }

    /// What to write so that the account of a device that turns sync on leads to its new space.
    pub(crate) async fn start_signed_in(
        &self,
        id: &str,
        to: &str,
        over: bool,
        now: i64,
    ) -> Result<Vec<Op>> {
        let Some((_, v)) = self.visitor(id, now).await? else {
            return Ok(vec![]);
        };
        let (was, led) = self.led(&v.person, now).await?;
        if led.is_some() && !over {
            return no(
                409,
                "account",
                "That account already syncs other devices. Ask them to let this one in.",
            );
        }
        let mut ops = vec![Op::Delete(visitor(id), "-".into())];
        ops.extend(Self::lead(&v.person, was, to));
        Ok(ops)
    }

    pub(crate) async fn ask(&self, r: &Request, id: &str, now: i64) -> Result<Response> {
        let ask: Ask = r.json()?;
        if ask.device.id() != id || ask.answer.is_some() || ask.told.is_some() {
            return no(400, "bad_request", "TimeBox sync did not understand that.");
        }
        let Some((row, mut v)) = self.visitor(id, now).await? else {
            return no(403, "signed_out", NOT_SIGNED_IN);
        };
        let Some(to) = self.led(&v.person, now).await?.1 else {
            return no(404, "gone", "Sync was turned off on your other devices.");
        };
        self.few("ask", r, 50, now).await?;
        let mut open = self.db.list(&asks(&to), "", "~").await?;
        open.retain(|row| row.until.is_none_or(|t| t > now) && row.key != id);
        if open.len() >= MOST_ASKS {
            return no(
                429,
                "too_many",
                "Too many devices are asking. Try again in 10 minutes.",
            );
        }
        v.asked = Some(to.clone());
        let until = now + ASK_SECONDS;
        let new = Row::new(asks(&to), id, &ask).until(until);
        // Where every device looks anyway, so that asking costs nothing while nobody does.
        for _ in 0..5 {
            let (mut head, private) = self.head(&to, timebox_sync::Stream::Private, now).await?;
            head.asked = until;
            let ops = vec![
                Op::Put(new.clone(), When::Always),
                row.next(&v),
                private.next(&head),
            ];
            if self.db.write(ops).await? {
                return Ok(Response::empty(201));
            }
        }
        no(
            409,
            "changed",
            "Something changed at the same moment. Try again.",
        )
    }

    async fn one(&self, to: &str, device: &str, now: i64) -> Result<(Row, Ask)> {
        match self.db.get(&asks(to), device, now).await? {
            Some(row) => {
                let ask = row.read()?;
                Ok((row, ask))
            }
            None => no(404, "not_asked", NOT_ASKED),
        }
    }

    /// The ask of the device that is asking.
    async fn own(&self, id: &str, now: i64) -> Result<(Row, Ask)> {
        match self.visitor(id, now).await?.and_then(|(_, v)| v.asked) {
            Some(to) => self.one(&to, id, now).await,
            None => no(404, "not_asked", NOT_ASKED),
        }
    }

    pub(crate) async fn see_own(&self, id: &str, now: i64) -> Result<Response> {
        Ok(Response::json(200, &self.own(id, now).await?.1))
    }

    pub(crate) async fn tell(&self, r: &Request, id: &str, now: i64) -> Result<Response> {
        let told: Told = r.json()?;
        let (row, mut ask) = self.own(id, now).await?;
        if ask.answer.is_none() || ask.told.is_some() || told.name.0.len() > 1_000 {
            return no(400, "bad_request", "TimeBox sync did not understand that.");
        }
        ask.told = Some(told);
        self.all(vec![row.next(&ask)]).await?;
        Ok(Response::empty(204))
    }

    pub(crate) async fn see_asks(&self, to: &str, now: i64) -> Result<Response> {
        let mut rows = self.db.list(&asks(to), "", "~").await?;
        rows.retain(|row| row.until.is_none_or(|t| t > now));
        let accounts = self.db.list(&space(to), "account#", "account#~").await?;
        let way = |row: &Row| row.key.split('#').nth(1).unwrap_or_default().to_string();
        Ok(Response::json(
            200,
            &Asks {
                asks: rows.iter().map(Row::read).collect::<Result<_>>()?,
                accounts: accounts.iter().map(way).collect(),
            },
        ))
    }

    pub(crate) async fn answer_ask(
        &self,
        r: &Request,
        to: &str,
        device: &str,
        now: i64,
    ) -> Result<Response> {
        let answer: Answer = r.json()?;
        let (row, mut ask) = self.one(to, device, now).await?;
        // All devices give the same one.
        if ask.answer.is_none() {
            ask.answer = Some(answer);
            self.all(vec![row.next(&ask)]).await?;
        }
        Ok(Response::empty(204))
    }

    pub(crate) async fn allow(
        &self,
        r: &Request,
        me: &Member,
        device: &str,
        now: i64,
    ) -> Result<Response> {
        let (row, ask) = self.one(&me.space, device, now).await?;
        let ops = vec![
            Op::Delete(row.kind, row.key),
            Op::Delete(visitor(device), "-".into()),
        ];
        self.add(&r.json()?, me, ask.device, ops, now).await
    }

    pub(crate) async fn refuse(&self, to: &str, device: &str) -> Result<Response> {
        self.db.clear(&asks(to), device, device).await?;
        Ok(Response::empty(204))
    }

    /// Accounts that lead to a space that ends.
    pub(crate) async fn forget_accounts(&self, id: &str, now: i64) -> Result<()> {
        for row in self.db.list(&space(id), "account#", "account#~").await? {
            let kind = format!("A#{}", row.key.split('#').nth(2).unwrap_or_default());
            let to = self.db.get(&kind, "-", now).await?;
            // It can lead elsewhere by now.
            if to.map(|t| t.read::<String>()).transpose()?.as_deref() == Some(id) {
                self.db.clear(&kind, "-", "-").await?;
            }
        }
        self.db.clear(&asks(id), "", "~").await
    }
}

impl Head {
    pub(crate) fn asking(&self, now: i64) -> bool {
        self.asked > now
    }
}
