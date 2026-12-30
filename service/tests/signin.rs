//! Signing in with a stand-in for Google and Apple, and letting a device in with a press.
mod running;

use std::io::{Read, Write};
use std::sync::Mutex;

use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use running::Running;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use timebox_core::{NewItem, Store};
use timebox_devices::{is_on, Account, Device, Devices, Error, Join, Wanting};
use timebox_sync::text;

/// Signs like Google does, and gives out its public key over HTTP.
struct StandIn {
    key: KeyPair,
    site: String,
}

impl StandIn {
    fn new() -> Self {
        let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let public = key.public_key();
        let part = |b: &[u8]| text::encode(b);
        let keys = json!({ "keys": [{ "kid": "one", "kty": "RSA",
            "n": part(public.modulus().big_endian_without_leading_zero()),
            "e": part(public.exponent().big_endian_without_leading_zero()) }] })
        .to_string();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for sock in listener.incoming() {
                let mut sock = sock.unwrap();
                let _ = sock.read(&mut [0; 4096]);
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
                let _ = write!(
                    sock,
                    "{head}\r\ncontent-length: {}\r\n\r\n{keys}",
                    keys.len()
                );
            }
        });
        Self { key, site }
    }

    fn token(&self, claims: &Value) -> String {
        let part = |v: &Value| text::encode(v.to_string().as_bytes());
        let signed = format!(
            "{}.{}",
            part(&json!({ "alg": "RS256", "kid": "one" })),
            part(claims)
        );
        let mut sign = vec![0; self.key.public_modulus_len()];
        let random = aws_lc_rs::rand::SystemRandom::new();
        self.key
            .sign(&RSA_PKCS1_SHA256, &random, signed.as_bytes(), &mut sign)
            .unwrap();
        format!("{signed}.{}", text::encode(&sign))
    }

    fn claims(&self, who: &str, nonce: &str) -> Value {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        json!({ "iss": self.site, "aud": "timebox-web", "sub": who, "iat": now, "exp": now + 600,
            "nonce": nonce, "email": format!("{who}@example.com") })
    }
}

async fn running(with: &StandIn) -> Running {
    Running::with(&[
        ("GOOGLE_CLIENT", "timebox-web"),
        ("SIGN_IN_STAND_IN", &with.site),
    ])
    .await
}

fn browser() -> reqwest::Client {
    let b = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    b.build().unwrap()
}

fn asked(address: &str, name: &str) -> String {
    let url = reqwest::Url::parse(address).unwrap();
    let found = url.query_pairs().find(|(n, _)| n == name);
    found.map(|(_, v)| v.into_owned()).unwrap_or_default()
}

const BACK: &str = "http://127.0.0.1:4999";
const VERIFIER: &str = "a-verifier-that-only-this-device-knows-1234567";

/// Goes to the stand-in's page. Gives back the address of the page.
async fn away(d: &Devices<'_>, back: &str) -> reqwest::Response {
    let challenge = text::encode(&Sha256::digest(VERIFIER.as_bytes()));
    let at = d.sign_in_at("google", back, &challenge, "state-of-the-app");
    browser().get(at).send().await.unwrap()
}

fn to(r: &reqwest::Response) -> String {
    r.headers()["location"].to_str().unwrap().into()
}

/// Comes back with `claims`, and gives where the browser goes then.
async fn back(s: &Running, form: &[(&str, &str)]) -> reqwest::Response {
    let at = format!("{}/signin/google/back", s.1);
    browser().post(at).form(form).send().await.unwrap()
}

async fn code(s: &Running, with: &StandIn, d: &Devices<'_>, who: &str) -> String {
    let page = to(&away(d, BACK).await);
    let token = with.token(&with.claims(who, &asked(&page, "nonce")));
    let end = to(&back(
        s,
        &[("state", &asked(&page, "state")), ("id_token", &token)],
    )
    .await);
    assert!(end.starts_with(BACK) && asked(&end, "state") == "state-of-the-app");
    asked(&end, "code")
}

struct Computer {
    name: &'static str,
    keys: String,
    site: String,
    store: Mutex<Store>,
}

impl Computer {
    fn new(s: &Running, name: &'static str) -> Self {
        let store = Store::in_memory().unwrap();
        store.put(&NewItem::own(name)).unwrap();
        Self {
            name,
            keys: Device::new().to_text().to_string(),
            site: s.1.clone(),
            store: Mutex::new(store),
        }
    }
    fn sync(&self) -> Devices<'_> {
        let device = Device::from_text(&self.keys).unwrap();
        Devices::new(&self.site, device, &self.store, self.name).unwrap()
    }
    fn tasks(&self) -> usize {
        self.store.lock().unwrap().items().unwrap().len()
    }
    async fn sign_in(&self, s: &Running, with: &StandIn, who: &str) -> Account {
        let code = code(s, with, &self.sync(), who).await;
        let got = self.sync().sign_in(&code, VERIFIER).await.unwrap();
        assert_eq!(got.email, Some(format!("{who}@example.com")));
        got.account
    }
    async fn wanting(&self) -> Vec<Wanting> {
        self.sync().wanting().await.unwrap().1
    }
}

fn refused<T>(r: Result<T, Error>, wanted: u16) {
    match r {
        Err(Error::Sync(timebox_devices::Problem::Refused { status, .. })) => {
            assert_eq!(status, wanted);
        }
        Err(e) => panic!("wrong problem: {e}"),
        Ok(_) => panic!("it was allowed"),
    }
}

#[tokio::test]
async fn a_signed_in_phone_gets_in_with_a_press_on_the_mac() {
    let with = StandIn::new();
    let s = running(&with).await;
    let (mac, phone) = (Computer::new(&s, "Mac"), Computer::new(&s, "Phone"));
    assert!(mac.sync().ways().await.unwrap().google);
    assert_eq!(mac.sign_in(&s, &with, "ann").await, Account::New);
    mac.sync().start_signed_in(false).await.unwrap();
    assert!(!mac.sync().round().await.unwrap().asking);
    assert_eq!(mac.sync().wanting().await.unwrap().0, ["google"]);

    assert_eq!(phone.sign_in(&s, &with, "ann").await, Account::Syncing);
    refused(phone.sync().start_signed_in(false).await, 409);
    let mut j = phone.sync().want_in().await.unwrap();
    assert_eq!(phone.sync().joining(&mut j).await.unwrap(), Join::Waiting);
    assert!(mac.sync().round().await.unwrap().asking);
    assert_eq!(mac.wanting().await, []);
    let Join::Number(shown) = phone.sync().joining(&mut j).await.unwrap() else {
        panic!("no number yet");
    };
    let seen = mac.wanting().await;
    assert_eq!((seen[0].name.as_str(), &seen[0].number), ("Phone", &shown));
    assert_eq!(phone.sync().join_in(&j).await.unwrap(), None);
    let wrong = Wanting {
        number: "000 00x".into(),
        ..seen[0].clone()
    };
    assert!(matches!(mac.sync().allow(&wrong).await, Err(Error::Gone)));
    mac.sync().allow(&seen[0]).await.unwrap();
    // The person looks at the phone only now.
    let still = phone.sync().joining(&mut j).await.unwrap();
    assert_eq!(still, Join::Number(shown));
    assert_eq!(phone.sync().join_in(&j).await.unwrap(), Some(true));
    phone.sync().round().await.unwrap();
    mac.sync().round().await.unwrap();
    assert_eq!((mac.tasks(), phone.tasks()), (2, 2));
    assert_eq!(mac.wanting().await, []);

    // The account ends with the sync it led to.
    phone.sync().end().await.unwrap();
    let later = Computer::new(&s, "Later");
    assert_eq!(later.sign_in(&s, &with, "ann").await, Account::New);
}

#[tokio::test]
async fn no_one_gets_in_without_the_person() {
    let with = StandIn::new();
    let s = running(&with).await;
    let (mac, thief) = (Computer::new(&s, "Mac"), Computer::new(&s, "Thief"));
    // Sync that was on before accounts existed.
    mac.sync().start().await.unwrap();
    assert_eq!(mac.sign_in(&s, &with, "bob").await, Account::Here);
    assert_eq!(mac.sign_in(&s, &with, "bob").await, Account::Here);

    refused(thief.sync().want_in().await.map(drop), 403);
    assert_eq!(thief.sign_in(&s, &with, "bob").await, Account::Syncing);
    let mut j = thief.sync().want_in().await.unwrap();
    mac.wanting().await;
    thief.sync().joining(&mut j).await.unwrap();
    let id = mac.wanting().await[0].id.clone();
    mac.sync().refuse(&id).await.unwrap();
    assert_eq!(thief.sync().joining(&mut j).await.unwrap(), Join::Over);
    assert_eq!(thief.sync().join_in(&j).await.unwrap(), Some(false));
    assert!(!is_on(&thief.store.lock().unwrap()).unwrap());
    // Starting over leaves the tasks of the others alone.
    thief.sync().start_signed_in(true).await.unwrap();
    mac.sync().round().await.unwrap();
    refused(
        async {
            let code = code(&s, &with, &mac.sync(), "bob").await;
            mac.sync().sign_in(&code, VERIFIER).await
        }
        .await,
        409,
    );
    mac.sync().end().await.unwrap();
    let next = Computer::new(&s, "Next");
    assert_eq!(next.sign_in(&s, &with, "bob").await, Account::Syncing);
}

#[tokio::test]
async fn only_a_real_token_for_this_very_trip_counts() {
    let with = StandIn::new();
    let s = running(&with).await;
    let mac = Computer::new(&s, "Mac");
    let sync = mac.sync();
    for bad in [
        "https://evil.example",
        "http://127.0.0.1:80@evil.example",
        "http://127.0.0.1:4999/x",
        "http://localhost:4999",
        "",
    ] {
        assert_eq!(away(&sync, bad).await.status(), 400, "{bad}");
    }
    assert_eq!(
        away(&sync, "studio.turtlebox.timebox://signin")
            .await
            .status(),
        302
    );

    let other = StandIn::new();
    type Change = fn(&mut Value);
    let wrong: [(&str, Change); 5] = [
        ("aud", |c| c["aud"] = "another-app".into()),
        ("iss", |c| c["iss"] = "https://evil.example".into()),
        ("exp", |c| c["exp"] = 1_700_000_000.into()),
        ("nonce", |c| c["nonce"] = "of another trip".into()),
        ("no nonce", |c| c["nonce"] = Value::Null),
    ];
    for (what, change) in wrong {
        let page = to(&away(&sync, BACK).await);
        let mut claims = with.claims("eve", &asked(&page, "nonce"));
        change(&mut claims);
        let state = asked(&page, "state");
        let end = to(&back(&s, &[("state", &state), ("id_token", &with.token(&claims))]).await);
        assert_eq!(asked(&end, "error"), "failed", "{what}");
    }
    let page = to(&away(&sync, BACK).await);
    let (state, nonce) = (asked(&page, "state"), asked(&page, "nonce"));
    let forged = other.token(&with.claims("eve", &nonce));
    let end = to(&back(&s, &[("state", &state), ("id_token", &forged)]).await);
    assert_eq!(asked(&end, "error"), "failed");
    // Each trip counts once.
    let real = with.token(&with.claims("eve", &nonce));
    let again = back(&s, &[("state", &state), ("id_token", &real)]).await;
    assert_eq!(again.status(), 400);

    let page = to(&away(&sync, BACK).await);
    let left = [
        ("state", &*asked(&page, "state")),
        ("error", "user_cancelled_authorize"),
    ];
    assert_eq!(asked(&to(&back(&s, &left).await), "error"), "access_denied");

    // A code is only of use to the app that sent the person.
    let code = code(&s, &with, &sync, "eve").await;
    refused(sync.sign_in(&code, "another verifier").await, 403);
    sync.sign_in(&code, VERIFIER).await.unwrap();
    refused(sync.sign_in(&code, VERIFIER).await, 403);
}
