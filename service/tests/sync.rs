//! The real client against the real service over HTTP. Set TABLE, BUCKET and AWS_ENDPOINT_URL to run it
//! against a stand-in for AWS instead of memory, or SYNC_SITE to check the one that is live. Each test
//! deletes what it made.
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use timebox_sync::wire::MOST_PART;
use timebox_sync::{text, Client, Device, Error, Keyring, Stream};

struct Running(Option<Child>, String);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Running {
    async fn new() -> Self {
        if let Ok(site) = std::env::var("SYNC_SITE") {
            return Self(None, site);
        }
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = free.local_addr().unwrap().to_string();
        drop(free);
        let site = format!("http://{at}");
        let child = Command::new(env!("CARGO_BIN_EXE_timebox-service"))
            .envs([("LISTEN", &at), ("SITE", &site)])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let s = Self(Some(child), site);
        for _ in 0..100 {
            if reqwest::get(format!("{}/health", s.1)).await.is_ok() {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the service did not start");
    }

    fn device(&self) -> Client {
        Client::new(&self.1, Device::new()).unwrap()
    }
}

fn texts(news: &timebox_sync::News) -> Vec<String> {
    let all = news.changes.iter();
    all.map(|c| String::from_utf8(c.to_vec()).unwrap())
        .collect()
}

fn refused<T>(r: Result<T, Error>, wanted: u16) {
    match r {
        Err(Error::Refused { status, .. }) => assert_eq!(status, wanted),
        Err(e) => panic!("wrong problem: {e}"),
        Ok(_) => panic!("it was allowed"),
    }
}

const S: Stream = Stream::Private;

#[tokio::test]
async fn a_change_reaches_a_linked_device_and_two_at_once_lose_nothing() {
    let s = Running::new().await;
    let (mac, phone) = (s.device(), s.device());
    let (ring, _) = mac.start().await.unwrap();
    refused(mac.start().await, 409);

    let code = phone.ask_link().await.unwrap();
    refused(phone.linked(&code).await, 403);
    refused(mac.approve_link("0000-0000-0000-0000", &ring).await, 404);
    let typed = code.to_lowercase().replace('-', "");
    mac.approve_link(&typed, &ring).await.unwrap();
    refused(mac.approve_link(&code, &ring).await, 404);
    let other = timebox_sync::LinkCode::new().code();
    assert!(matches!(phone.linked(&other).await, Err(Error::Locked)));
    let theirs = phone.linked(&code).await.unwrap();
    assert!(theirs == ring);

    assert_eq!(mac.send(&ring, S, 0, b"one").await.unwrap(), 1);
    assert!(matches!(
        phone.send(&theirs, S, 0, b"two").await,
        Err(Error::Behind(1))
    ));
    let news = phone.fetch(&theirs, S, 0).await.unwrap();
    assert_eq!(texts(&news), ["one"]);
    assert_eq!(phone.send(&theirs, S, news.last, b"two").await.unwrap(), 2);
    assert_eq!(texts(&mac.fetch(&ring, S, 1).await.unwrap()), ["two"]);
    assert!(mac
        .fetch(&ring, Stream::Shared, 0)
        .await
        .unwrap()
        .changes
        .is_empty());

    let both = tokio::join!(mac.send(&ring, S, 2, b"a"), phone.send(&theirs, S, 2, b"b"));
    assert!(both.0.is_ok() != both.1.is_ok());
    assert_eq!(mac.fetch(&ring, S, 0).await.unwrap().last, 3);
    mac.forget().await.unwrap();
}

#[tokio::test]
async fn a_device_that_was_off_for_months_gets_the_full_copy() {
    let s = Running::new().await;
    let mac = s.device();
    let (ring, _) = mac.start().await.unwrap();
    for n in 0..4 {
        mac.send(&ring, S, n, format!("change {n}").as_bytes())
            .await
            .unwrap();
    }
    let all = vec![7; MOST_PART + 10];
    mac.send_copy(&ring, S, 3, &all).await.unwrap();
    refused(mac.send_copy(&ring, S, 2, b"older").await, 409);
    refused(mac.send_copy(&ring, S, 9, b"from the future").await, 409);

    let news = mac.fetch(&ring, S, 1).await.unwrap();
    assert!(news.copy.as_ref().is_some_and(|c| **c == all));
    assert_eq!((texts(&news), news.last), (vec!["change 3".to_string()], 4));
    let near = mac.fetch(&ring, S, 3).await.unwrap();
    assert!(near.copy.is_none());
    assert_eq!(near.changes.len(), 1);

    mac.send_copy(&ring, S, 4, b"newer").await.unwrap();
    let news = mac.fetch(&ring, S, 0).await.unwrap();
    assert_eq!(**news.copy.as_ref().unwrap(), b"newer"[..]);
    assert_eq!(mac.send(&ring, S, 4, b"on we go").await.unwrap(), 5);
    mac.forget().await.unwrap();
}

#[tokio::test]
async fn a_removed_device_is_out_and_the_recovery_code_still_works() {
    let s = Running::new().await;
    let (mac, lost, new) = (s.device(), s.device(), s.device());
    let (ring, recovery) = mac.start().await.unwrap();
    let code = lost.ask_link().await.unwrap();
    mac.approve_link(&code, &ring).await.unwrap();
    let old = lost.linked(&code).await.unwrap();
    mac.send(&ring, S, 0, b"before").await.unwrap();

    let known = mac.members().await.unwrap();
    assert_eq!(known.devices.len(), 2);
    let gone = lost.device().public().id();
    let mut partial = known.clone();
    partial.devices.retain(|d| d.id() == gone);
    refused(mac.remove(&ring, &gone, &partial).await, 409);
    let ring = mac.remove(&ring, &gone, &known).await.unwrap();
    refused(lost.fetch(&old, S, 0).await, 403);
    refused(lost.keyring().await, 403);

    mac.send(&ring, S, 1, b"after").await.unwrap();
    assert!(matches!(mac.fetch(&old, S, 1).await, Err(Error::NewerKey)));

    // Every device is lost, and only the paper is left.
    let back: Keyring = new.recover(&recovery.code()).await.unwrap();
    assert_eq!(
        texts(&new.fetch(&back, S, 0).await.unwrap()),
        ["before", "after"]
    );
    refused(
        s.device()
            .recover(&timebox_sync::Recovery::new().code())
            .await,
        403,
    );
    let paper = Client::new(&s.1, recovery.device()).unwrap();
    refused(paper.fetch(&back, S, 0).await, 403);
    new.forget().await.unwrap();
    refused(mac.fetch(&ring, S, 0).await, 403);
}

#[tokio::test]
async fn strangers_and_bad_requests_get_nowhere() {
    let s = Running::new().await;
    let (mine, theirs) = (s.device(), s.device());
    let (ring, _) = mine.start().await.unwrap();
    let (other, _) = theirs.start().await.unwrap();
    mine.send(&ring, S, 0, b"mine").await.unwrap();
    assert!(theirs.fetch(&other, S, 0).await.unwrap().changes.is_empty());
    refused(s.device().fetch(&ring, S, 0).await, 403);
    refused(mine.send(&ring, S, 1, &vec![0; 400_000]).await, 413);
    // One that is in sync already can't be pulled into another space.
    let id = theirs.device().public().id();
    refused(theirs.ask_link().await, 409);
    refused(
        mine.remove(&ring, &id, &mine.members().await.unwrap())
            .await,
        404,
    );

    let plain = reqwest::Client::new();
    let url = format!("{}/v1/changes?stream=private&after=0", s.1);
    assert_eq!(plain.get(&url).send().await.unwrap().status(), 401);
    let device = mine.device();
    let path = "/v1/changes?stream=private&after=0";
    for (time, wanted) in [(1_000, 401), (now(), 200)] {
        let got = plain
            .get(&url)
            .header("x-tb-device", device.public().id())
            .header("x-tb-time", time)
            .header("x-tb-sign", device.sign("GET", path, time, b""))
            .send();
        assert_eq!(got.await.unwrap().status(), wanted);
    }
    mine.forget().await.unwrap();
    theirs.forget().await.unwrap();
}

#[tokio::test]
async fn an_ai_finds_its_way_in_from_the_address_alone() {
    let s = Running::new().await;
    let mac = s.device();
    let (ring, _) = mac.start().await.unwrap();
    mac.set_zone("America/Los_Angeles").await.unwrap();

    let ai = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let ask = |method: &str, args: Value| {
        let ask = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": args });
        ai.post(format!("{}/mcp", s.1)).json(&ask)
    };
    let get = async |url: String| {
        ai.get(url)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };

    let no = ask("ping", json!({})).send().await.unwrap();
    assert_eq!(no.status(), 401);
    let about = no.headers()["www-authenticate"].to_str().unwrap();
    let about = about.split('"').nth(1).unwrap().to_string();
    let site = get(about).await["authorization_servers"][0].clone();
    let site = site.as_str().unwrap();
    let ways = get(format!("{site}/.well-known/oauth-authorization-server")).await;
    let way = |name: &str| ways[name].as_str().unwrap().to_string();

    let back = "https://claude.ai/api/mcp/auth_callback";
    let me = json!({ "client_name": "Claude", "redirect_uris": [back] });
    let me = ai
        .post(way("registration_endpoint"))
        .json(&me)
        .send()
        .await
        .unwrap();
    let me = me.json::<Value>().await.unwrap()["client_id"]
        .as_str()
        .unwrap()
        .to_string();
    let challenge = text::encode(&Sha256::digest(b"verifier"));
    let ways_in = [
        ("response_type", "code"),
        ("client_id", &me),
        ("redirect_uri", back),
        ("state", "s"),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ];
    let page = ai
        .get(way("authorization_endpoint"))
        .query(&ways_in)
        .send()
        .await
        .unwrap();
    let cookie = page.headers()["set-cookie"].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_string();
    let html = page.text().await.unwrap();
    let code = &html.split("class=\"code\">").nth(1).unwrap()[..9];

    let asking = mac.asking(code).await.unwrap();
    assert_eq!(asking.name, "Claude");
    let connection = mac.let_in(code, &asking, &ring).await.unwrap();
    let done = ai
        .get(format!("{site}/oauth/finish"))
        .header("cookie", cookie);
    let done = done.send().await.unwrap();
    let to = reqwest::Url::parse(done.headers()["location"].to_str().unwrap()).unwrap();
    let code = to
        .query_pairs()
        .find(|(n, _)| n == "code")
        .unwrap()
        .1
        .into_owned();
    let form = [
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("client_id", &me),
        ("redirect_uri", back),
        ("code_verifier", "verifier"),
    ];
    let token = ai
        .post(way("token_endpoint"))
        .form(&form)
        .send()
        .await
        .unwrap();
    let token = token.json::<Value>().await.unwrap()["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    let task = json!({ "name": "add_task", "arguments": { "title": "Say hello" } });
    let made = ask("tools/call", task.clone())
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        made.json::<Value>().await.unwrap()["result"]["isError"],
        false
    );
    let news = mac.fetch(&ring, Stream::Shared, 0).await.unwrap();
    assert!(texts(&news)[0].contains("Say hello"));

    mac.disconnect(&connection.id).await.unwrap();
    let out = ask("tools/call", task)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(out.status(), 401);
    mac.forget().await.unwrap();
}

fn now() -> i64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    t.unwrap().as_secs().cast_signed()
}
