//! An AI service being let in, with the clock in our hands.
use std::collections::HashMap;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use timebox_core::{Change, NewItem, Scope, State, Store};
use timebox_service::{Db, Request, Response, Service, SignInWith};
use timebox_sync::wire::{Append, Approve, Asking, Changes, Connection, Locked, NewSpace};
use timebox_sync::{text, Device, Keyring, Stream};

const T: i64 = 1_800_000_000;
const BACK: &str = "https://claude.ai/api/mcp/auth_callback";

struct World {
    service: Service,
    device: Device,
    ring: Keyring,
}

fn body(r: &Response) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_default()
}

fn header<'a>(r: &'a Response, name: &str) -> &'a str {
    r.headers
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("", |(_, v)| v)
}

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

impl World {
    async fn new() -> Self {
        let service = Service {
            db: Db::memory(),
            site: "https://sync.test".into(),
            secret: String::new(),
            with: SignInWith::default(),
        };
        let w = Self {
            service,
            device: Device::new(),
            ring: Keyring::default(),
        };
        let (device, back) = (w.device.public(), Device::new().public());
        let new = NewSpace {
            keyring: Locked(w.ring.lock_to(&device).unwrap()),
            recovery_keyring: Locked(w.ring.lock_to(&back).unwrap()),
            proof: Locked(vec![1]),
            device,
            recovery: back,
            over: false,
        };
        assert_eq!(
            w.mine("POST", "/v1/space", &json!(new), T).await.status,
            201
        );
        w
    }

    async fn ask(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
        now: i64,
    ) -> Response {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let headers = headers.iter().map(|(n, v)| ((*n).into(), (*v).into()));
        let r = Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            headers: HashMap::from_iter(headers),
            body: body.into(),
        };
        self.service.answer(&r, now).await
    }

    async fn mine(&self, method: &str, path: &str, body: &Value, now: i64) -> Response {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let sign = self.device.sign(method, path, now, body.as_bytes());
        let (id, time) = (self.device.public().id(), now.to_string());
        let headers = [
            ("x-tb-device", id.as_str()),
            ("x-tb-time", &time),
            ("x-tb-sign", &sign),
        ];
        self.ask(method, path, &headers, &body, now).await
    }

    async fn register(&self, back: &str) -> Response {
        let asked = json!({ "client_name": "Claude <b>", "redirect_uris": [back] }).to_string();
        self.ask("POST", "/oauth/register", &[], &asked, T).await
    }

    /// The page a browser gets: its cookie and the code on it.
    async fn open(&self, client: &str, back: &str) -> (String, String) {
        let challenge = text::encode(&Sha256::digest(b"verifier"));
        let ask = form(&[
            ("response_type", "code"),
            ("client_id", client),
            ("redirect_uri", back),
            ("state", "s t"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        let page = self
            .ask("GET", &format!("/oauth/authorize?{ask}"), &[], "", T)
            .await;
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body.clone()).unwrap();
        assert!(!html.contains("<b>Claude <b>"), "the name is not escaped");
        let code = html.split("class=\"code\">").nth(1).unwrap()[..9].to_string();
        (
            header(&page, "set-cookie")
                .split(';')
                .next()
                .unwrap()
                .into(),
            code,
        )
    }

    async fn approve(&self, code: &str, now: i64) -> Response {
        let path = format!("/v1/asking/{code}");
        let got = self.mine("GET", &path, &Value::Null, now).await;
        if got.status != 200 {
            return got;
        }
        let asking: Asking = serde_json::from_slice(&got.body).unwrap();
        let keyring = Locked(self.ring.shared.lock_to(&asking.lockbox).unwrap());
        self.mine(
            "POST",
            &path,
            &json!(Approve {
                keyring,
                proof: None
            }),
            now,
        )
        .await
    }

    async fn finish(&self, cookie: &str, now: i64) -> Response {
        self.ask("GET", "/oauth/finish", &[("cookie", cookie)], "", now)
            .await
    }

    async fn token(&self, pairs: &[(&str, &str)], now: i64) -> Response {
        self.ask("POST", "/oauth/token", &[], &form(pairs), now)
            .await
    }

    async fn ping(&self, access: &str, now: i64) -> Response {
        let bearer = format!("Bearer {access}");
        let ask = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        self.ask("POST", "/mcp", &[("authorization", &bearer)], ask, now)
            .await
    }

    /// Client id, connection, and the code Claude gets.
    async fn let_in(&self) -> (String, Connection, String) {
        let client = body(&self.register(BACK).await)["client_id"]
            .as_str()
            .unwrap()
            .to_string();
        let (cookie, code) = self.open(&client, BACK).await;
        let connection = self.approve(&code, T).await;
        assert_eq!(connection.status, 201);
        let done = self.finish(&cookie, T).await;
        assert_eq!(done.status, 302);
        let to = url::Url::parse(header(&done, "location")).unwrap();
        assert!(to.as_str().starts_with(BACK));
        let given: HashMap<_, _> = to.query_pairs().into_owned().collect();
        assert_eq!(given["state"], "s t");
        (
            client,
            serde_json::from_slice(&connection.body).unwrap(),
            given["code"].clone(),
        )
    }
}

#[tokio::test]
async fn claude_gets_in_only_after_approval_and_stays_with_refreshes() {
    let w = World::new().await;
    let (client, connection, code) = w.let_in().await;
    assert_eq!(connection.name, "Claude <b>");
    let ask = |verifier| {
        [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("client_id", &client),
            ("redirect_uri", BACK),
            ("code_verifier", verifier),
        ]
    };
    assert_eq!(
        body(&w.token(&ask("guess"), T).await)["error"],
        "invalid_grant"
    );
    let first = body(&w.token(&ask("verifier"), T).await);
    assert_eq!(
        w.token(&ask("verifier"), T).await.status,
        400,
        "a code works once"
    );

    let access = first["access_token"].as_str().unwrap();
    assert_eq!(w.ping(access, T + 3_599).await.status, 200);
    let late = w.ping(access, T + 3_600).await;
    assert_eq!(late.status, 401);
    assert!(header(&late, "www-authenticate")
        .contains("https://sync.test/.well-known/oauth-protected-resource"));

    let refresh = first["refresh_token"].as_str().unwrap();
    assert_eq!(
        w.ping(refresh, T).await.status,
        401,
        "a refresh token opens nothing itself"
    );
    let again = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
        ("client_id", client.as_str()),
    ];
    let second = body(&w.token(&again, T + 4_000).await);
    assert_eq!(
        w.ping(second["access_token"].as_str().unwrap(), T + 4_000)
            .await
            .status,
        200
    );
    assert_eq!(
        w.token(&again, T + 4_060).await.status,
        200,
        "the answer may have been lost"
    );
    assert_eq!(w.token(&again, T + 4_200).await.status, 400);

    let gone = format!("/v1/connections/{}", connection.id);
    assert_eq!(
        w.mine("DELETE", &gone, &Value::Null, T + 4_000)
            .await
            .status,
        204
    );
    assert_eq!(
        w.ping(second["access_token"].as_str().unwrap(), T + 4_001)
            .await
            .status,
        401
    );
    let newer = [
        ("grant_type", "refresh_token"),
        ("refresh_token", second["refresh_token"].as_str().unwrap()),
        ("client_id", &client),
    ];
    assert_eq!(w.token(&newer, T + 4_001).await.status, 400);
}

#[tokio::test]
async fn codes_and_pages_are_only_good_for_what_they_were_made_for() {
    let w = World::new().await;
    let client = body(&w.register(BACK).await)["client_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (cookie, code) = w.open(&client, BACK).await;
    assert_eq!(w.finish(&cookie, T).await.status, 400, "not approved yet");
    assert_eq!(w.approve("AAAA-AAAA", T).await.status, 404);
    assert_eq!(w.approve(&code, T + 600).await.status, 404, "too late");
    assert_eq!(w.approve(&code, T + 599).await.status, 201);
    assert_eq!(w.approve(&code, T + 599).await.status, 404, "only once");
    let (other, _) = w.open(&client, BACK).await;
    let (_, secret) = other.split_once('.').unwrap();
    let forged = format!("{}.{secret}", cookie.split_once('.').unwrap().0);
    assert_eq!(w.finish(&forged, T).await.status, 400, "another browser");
    assert_eq!(w.finish(&cookie, T).await.status, 302);
    assert_eq!(w.finish(&cookie, T).await.status, 400, "used");
}

#[tokio::test]
async fn answers_go_only_to_addresses_we_know() {
    let w = World::new().await;
    for bad in [
        "https://evil.example/cb",
        "http://claude.ai/cb",
        "https://claude.ai.evil.example/cb",
        "https://claude.ai@evil.example/",
        "https://claude.ai:8443/cb",
        "javascript:alert(1)",
        "http://localhost.evil.example/cb",
        "https://claude.ai/cb#x",
    ] {
        assert_eq!(w.register(bad).await.status, 400, "{bad}");
    }
    let client = body(&w.register("http://localhost:3118/callback").await)["client_id"]
        .as_str()
        .unwrap()
        .to_string();
    w.open(&client, "http://localhost:51234/callback").await;
    for other in [
        BACK,
        "http://localhost:3118/other",
        "http://127.0.0.1:3118/callback",
    ] {
        let ask = form(&[
            ("response_type", "code"),
            ("client_id", &client),
            ("redirect_uri", other),
            ("code_challenge_method", "S256"),
        ]);
        let page = w
            .ask("GET", &format!("/oauth/authorize?{ask}"), &[], "", T)
            .await;
        assert_eq!(
            (page.status, header(&page, "location")),
            (400, ""),
            "{other}"
        );
    }
}

impl World {
    async fn call(&self, access: &str, tool: &str, args: Value) -> Value {
        let bearer = format!("Bearer {access}");
        let ask = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let r = self
            .ask(
                "POST",
                "/mcp",
                &[("authorization", &bearer)],
                &ask.to_string(),
                T,
            )
            .await;
        let r = body(&r)["result"].clone();
        assert_eq!(r["isError"], false, "{r}");
        serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// Sends what is new in `store`, and takes in the rest. `last` is how far it has read.
    async fn sync(&self, store: &Store, last: &mut u64, sent: &mut i64) {
        let path = format!("/v1/changes?stream=shared&after={last}");
        let got = self.mine("GET", &path, &Value::Null, T).await;
        let got: Changes = serde_json::from_slice(&got.body).unwrap();
        for c in got.changes {
            let plain = self
                .ring
                .shared
                .open_change(Stream::Shared, &c.data.0)
                .unwrap();
            store
                .apply(&serde_json::from_slice::<Vec<Change>>(&plain).unwrap())
                .unwrap();
            *last = c.number;
        }
        let (out, cursor) = store.outgoing(Scope::Shared, *sent).unwrap();
        *sent = cursor;
        if !out.is_empty() {
            let plain = serde_json::to_vec(&out).unwrap();
            let data = Locked(self.ring.shared.lock_change(Stream::Shared, &plain));
            let a = Append {
                stream: Stream::Shared,
                after: *last,
                data,
            };
            assert_eq!(
                self.mine("POST", "/v1/changes", &json!(a), T).await.status,
                200
            );
            *last += 1;
        }
    }
}

#[tokio::test]
async fn a_question_reaches_the_person_and_the_answer_goes_back() {
    let w = World::new().await;
    let (client, _, code) = w.let_in().await;
    let pairs = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("client_id", &client),
        ("redirect_uri", BACK),
        ("code_verifier", "verifier"),
    ];
    let access = body(&w.token(&pairs, T).await)["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let zone = json!({ "zone": "America/Los_Angeles" });
    assert_eq!(w.mine("PUT", "/v1/zone", &zone, T).await.status, 204);
    assert_eq!(
        w.mine("PUT", "/v1/zone", &json!({ "zone": "Moon" }), T)
            .await
            .status,
        400
    );

    let mac = Store::in_memory().unwrap();
    mac.sync_as("mac", b"key").unwrap();
    mac.put(&NewItem::own("My secret")).unwrap();
    let (mut last, mut sent) = (0, 0);

    let made = w.call(&access, "add_task", json!({ "title": "Pick a logo", "ask": "Which one?", "options": ["A", "B"], "due": "2027-01-08T15:00" })).await;
    let id = made["id"].as_str().unwrap();
    w.sync(&mac, &mut last, &mut sent).await;
    let task = mac.item(id).unwrap();
    assert_eq!((task.ask.as_str(), task.options.len()), ("Which one?", 2));
    // Three in the afternoon in California, not in the data center.
    assert_eq!(task.due, Some(1_799_449_200_000));
    mac.reply(id, "B, but bigger").unwrap();
    w.sync(&mac, &mut last, &mut sent).await;
    // A device whose clock is years ahead can't have the last word for good.
    let mut wrong = mac.everything(Scope::Shared).unwrap();
    wrong.retain(|c| c.field == "title");
    wrong[0].value = json!("From the future");
    wrong[0].at = (T + 9 * 366 * 86_400) * 1000;
    let data = Locked(
        w.ring
            .shared
            .lock_change(Stream::Shared, &serde_json::to_vec(&wrong).unwrap()),
    );
    let a = Append {
        stream: Stream::Shared,
        after: last,
        data,
    };
    assert_eq!(
        w.mine("POST", "/v1/changes", &json!(a), T).await.status,
        200
    );
    let got = w.call(&access, "get_task", json!({ "id": id })).await;
    assert!(!got.to_string().contains("future"));
    last += 1;

    let got = w.call(&access, "read_replies", json!({})).await;
    assert_eq!(got["tasks"][0]["replies"][0]["text"], "B, but bigger");
    let all = w
        .call(&access, "list_tasks", json!({ "show": "with_ai" }))
        .await;
    assert!(!all.to_string().contains("secret"));
    w.call(
        &access,
        "update_task",
        json!({ "id": id, "note": "Made it bigger", "done": true }),
    )
    .await;
    w.sync(&mac, &mut last, &mut sent).await;
    assert_eq!(mac.item(id).unwrap().state, State::Done);
    assert_eq!(last, 4, "reading adds nothing");

    // The same after the changes were put together in one copy.
    let plain = serde_json::to_vec(&mac.everything(Scope::Shared).unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&plain).contains("secret"));
    let locked = w.ring.shared.lock_copy(Stream::Shared, 4, &plain);
    let (path, time) = ("/v1/copy/shared/4/0", T.to_string());
    let (who, sign) = (
        w.device.public().id(),
        w.device.sign("PUT", path, T, &locked),
    );
    let r = Request {
        method: "PUT".into(),
        path: path.into(),
        query: String::new(),
        headers: [
            ("x-tb-device", who),
            ("x-tb-time", time),
            ("x-tb-sign", sign),
        ]
        .map(|(n, v)| (n.into(), v))
        .into(),
        body: locked,
    };
    assert_eq!(w.service.answer(&r, T).await.status, 204);
    let copy = json!({ "stream": "shared", "upto": 4, "parts": 1 });
    assert_eq!(w.mine("POST", "/v1/copy", &copy, T).await.status, 204);
    let got = w.call(&access, "get_task", json!({ "id": id })).await;
    assert!(got.to_string().contains("Made it bigger"));
}

#[tokio::test]
async fn nothing_works_around_cloudfront() {
    let mut w = World::new().await;
    w.service.secret = "from cloudfront".into();
    assert_eq!(w.ask("GET", "/health", &[], "", T).await.status, 403);
    assert_eq!(
        w.ask(
            "GET",
            "/health",
            &[("x-tb-origin", "from cloudfront")],
            "",
            T
        )
        .await
        .status,
        200
    );
}
