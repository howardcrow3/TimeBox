use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::wire::{
    Append, Appended, Approve, Ask, Asking, Asks, Changes, Connection, Copy, For, Link, Locked,
    Members, NewCopy, NewSpace, Problem, Remove, SignIn, SignedIn, Told, Ways, Zone, MOST_PART,
};
use crate::{
    lock_to, promise, text, Answer, Asker, Device, Error, Keyring, LinkCode, Public, Recovery,
    Result, Stream,
};

/// What came in for one stream.
#[derive(Debug, Default)]
pub struct News {
    /// A full copy, when this device was too far behind. It comes before `changes`.
    pub copy: Option<Zeroizing<Vec<u8>>>,
    /// Oldest first, as they were given to [`Client::send`].
    pub changes: Vec<Zeroizing<Vec<u8>>>,
    /// Remember it, and give it back as `after` the next time.
    pub last: u64,
    /// Seconds to wait before asking again, at least.
    pub wait: u32,
    /// A signed-in device wants to be let in: see [`Client::asks`].
    pub asking: bool,
}

/// Talks to the service for one device.
pub struct Client {
    http: reqwest::Client,
    site: String,
    device: Device,
}

impl Client {
    pub fn new(site: &str, device: Device) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| Error::Offline)?;
        Ok(Self {
            http,
            site: site.trim_end_matches('/').into(),
            device,
        })
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let sign = self
            .device
            .sign(method.as_str(), path, time.cast_signed(), &body);
        let answer = self
            .http
            .request(method, format!("{}{path}", self.site))
            .header("x-tb-device", self.device.public().id())
            .header("x-tb-time", time)
            .header("x-tb-sign", sign)
            .body(body)
            .send()
            .await
            .map_err(|_| Error::Offline)?;
        let status = answer.status();
        let body = answer.bytes().await.map_err(|_| Error::Offline)?;
        if status.is_success() {
            return Ok(body.into());
        }
        match serde_json::from_slice::<Problem>(&body) {
            Ok(Problem {
                last: Some(last), ..
            }) => Err(Error::Behind(last)),
            Ok(p) => Err(Error::Refused {
                status: status.as_u16(),
                message: p.message,
            }),
            Err(_) => Err(Error::Offline),
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(serde_json::from_slice(
            &self.call(reqwest::Method::GET, path, vec![]).await?,
        )?)
    }

    async fn post(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>> {
        self.call(reqwest::Method::POST, path, serde_json::to_vec(body)?)
            .await
    }

    async fn delete(&self, path: &str) -> Result<()> {
        self.call(reqwest::Method::DELETE, path, vec![])
            .await
            .map(drop)
    }

    /// Turns sync on. Show the person the recovery code, and keep the keyring in the keychain.
    pub async fn start(&self) -> Result<(Keyring, Recovery)> {
        self.begin(false).await
    }

    /// `over`: also if the account this device signed in with has other devices. It leads here from now
    /// on, and they go on without it.
    pub async fn begin(&self, over: bool) -> Result<(Keyring, Recovery)> {
        let (keyring, recovery) = (Keyring::default(), Recovery::new());
        let (device, back) = (self.device.public(), recovery.device().public());
        let new = NewSpace {
            keyring: Locked(keyring.lock_to(&device)?),
            recovery_keyring: Locked(keyring.lock_to(&back)?),
            proof: Locked(keyring.vouch(&recovery.secret())),
            device,
            recovery: back,
            over,
        };
        self.post("/v1/space", &new).await?;
        Ok((keyring, recovery))
    }

    pub async fn ways(&self) -> Result<Ways> {
        self.get("/signin").await
    }

    /// Where the browser goes to sign in. It ends at `back` with a code for [`Client::sign_in`], and
    /// with `state`.
    pub fn sign_in_at(&self, way: &str, back: &str, challenge: &str, state: &str) -> String {
        let back = back.replace(':', "%3A").replace('/', "%2F");
        format!(
            "{}/signin/{way}?back={back}&challenge={challenge}&state={state}",
            self.site
        )
    }

    /// `verifier` is what the `challenge` was made from, so a code that leaks is of no use.
    pub async fn sign_in(&self, code: String, verifier: String) -> Result<SignedIn> {
        let answer = self.post("/v1/signin", &SignIn { code, verifier }).await?;
        Ok(serde_json::from_slice(&answer)?)
    }

    /// Asks the devices of the account this one signed in with. Works for 10 minutes.
    pub async fn ask(&self, asker: &Asker) -> Result<()> {
        let device = self.device.public();
        let ask = Ask {
            promise: asker.promise(&device),
            device,
            answer: None,
            told: None,
        };
        self.post("/v1/ask", &ask).await.map(drop)
    }

    /// The answer, once there is one. Refused with 404 when the ask is gone.
    pub async fn answered(&self) -> Result<Option<Answer>> {
        Ok(self.get::<Ask>("/v1/ask").await?.answer)
    }

    /// The last step before the person compares numbers. `answer` must not change after this.
    pub async fn tell(&self, asker: &Asker, answer: &Answer, name: &str) -> Result<()> {
        let told = Told {
            nonce: asker.nonce(),
            name: Locked(lock_to(&answer.lockbox, "name", name.as_bytes())?),
        };
        self.post("/v1/ask/told", &told).await.map(drop)
    }

    /// The first keyring, after the person saw the same number on both. Refused with 403 until then.
    pub async fn allowed(&self, asker: &Asker, answer: &Answer) -> Result<Keyring> {
        self.proven(&*asker.secret(&self.device, answer)?).await
    }

    /// Who wants to be let in, for a device that is in.
    pub async fn asks(&self) -> Result<Asks> {
        self.get("/v1/asks").await
    }

    pub async fn answer(&self, ask: &Ask, answer: &Answer) -> Result<()> {
        self.post(&format!("/v1/asks/{}/answer", ask.device.id()), answer)
            .await
            .map(drop)
    }

    /// Lets in a device whose number the person compared.
    pub async fn allow(&self, ask: &Ask, keyring: &Keyring) -> Result<()> {
        let nonce = ask.told.as_ref().ok_or(Error::Locked)?.nonce;
        if promise(&ask.device, &nonce) != ask.promise {
            return Err(Error::Locked);
        }
        let approve = Approve {
            keyring: Locked(keyring.lock_to(&ask.device)?),
            proof: Some(Locked(keyring.vouch(&*keyring.asker(&ask.device, &nonce)?))),
        };
        self.post(&format!("/v1/asks/{}", ask.device.id()), &approve)
            .await
            .map(drop)
    }

    pub async fn refuse(&self, device: &str) -> Result<()> {
        self.delete(&format!("/v1/asks/{device}")).await
    }

    /// Asks to be let in. The person types the code on a device that is in, within 10 minutes;
    /// [`Client::linked`] works from then on. Nobody but the person may see the code.
    pub async fn ask_link(&self) -> Result<String> {
        let (device, code) = (self.device.public(), LinkCode::new());
        let link = Link {
            find: code.find(),
            seal: Locked(code.seal(&device)),
            device,
        };
        self.post("/v1/links", &link).await?;
        Ok(code.code())
    }

    /// The first keyring of a device that asked with `code`. Refused with 403 until the person has typed it.
    pub async fn linked(&self, code: &str) -> Result<Keyring> {
        self.proven(&LinkCode::from_code(code)?.secret()).await
    }

    async fn proven(&self, secret: &[u8; 32]) -> Result<Keyring> {
        let got: Approve = self.get("/v1/keyring").await?;
        let keyring = Keyring::unlock(&self.device, &got.keyring.0)?;
        keyring.vouched(secret, &got.proof.ok_or(Error::Locked)?.0)?;
        Ok(keyring)
    }

    /// Lets in the device that shows `code`. Gives back which one it was.
    pub async fn approve_link(&self, code: &str, keyring: &Keyring) -> Result<Public> {
        let code = LinkCode::from_code(code)?;
        let path = format!("/v1/links/{}", code.find());
        let link: Link = self.get(&path).await?;
        // The service could have answered with a device of its own.
        if !code.fits(&link.device, &link.seal.0) {
            return Err(Error::Locked);
        }
        let approve = Approve {
            keyring: Locked(keyring.lock_to(&link.device)?),
            proof: Some(Locked(keyring.vouch(&code.secret()))),
        };
        self.post(&path, &approve).await?;
        Ok(link.device)
    }

    /// Lets this new device in with the recovery code alone.
    pub async fn recover(&self, code: &str) -> Result<Keyring> {
        let recovery = Recovery::from_code(code)?;
        let back = Self {
            http: self.http.clone(),
            site: self.site.clone(),
            device: recovery.device(),
        };
        let keyring = back.proven(&recovery.secret()).await?;
        back.approve_link(&self.ask_link().await?, &keyring).await?;
        Ok(keyring)
    }

    /// Also after [`Error::NewerKey`], when a device was removed elsewhere.
    pub async fn keyring(&self) -> Result<Keyring> {
        let got: Approve = self.get("/v1/keyring").await?;
        Keyring::unlock(&self.device, &got.keyring.0)
    }

    pub async fn members(&self) -> Result<Members> {
        self.get("/v1/members").await
    }

    /// Everything after `after`, however much it is.
    pub async fn fetch(&self, keyring: &Keyring, stream: Stream, after: u64) -> Result<News> {
        let keys = keyring.of(stream);
        let mut news = News {
            last: after,
            ..News::default()
        };
        loop {
            let last = news.last;
            let got: Changes = self
                .get(&format!("/v1/changes?stream={stream}&after={last}"))
                .await?;
            news.wait = got.wait;
            news.asking = got.asking;
            if got.copy {
                let copy: Copy = self.get(&format!("/v1/copy/{stream}")).await?;
                let mut locked = vec![];
                for n in 0..copy.parts {
                    let path = format!("/v1/copy/{stream}/{}/{n}", copy.upto);
                    locked.extend(self.call(reqwest::Method::GET, &path, vec![]).await?);
                }
                news.copy = Some(keys.open_copy(stream, copy.upto, &locked)?);
                news.changes.clear();
                news.last = copy.upto;
                continue;
            }
            for c in got.changes {
                if c.number != news.last + 1 {
                    return Err(Error::Malformed);
                }
                news.changes.push(keys.open_change(stream, &c.data.0)?);
                news.last = c.number;
            }
            if news.last >= got.last || news.last == last {
                return Ok(news);
            }
        }
    }

    /// Adds one batch of changes after the last one read. On [`Error::Behind`], fetch and send again.
    pub async fn send(
        &self,
        keyring: &Keyring,
        stream: Stream,
        after: u64,
        change: &[u8],
    ) -> Result<u64> {
        let data = Locked(keyring.of(stream).lock_change(stream, change));
        let answer = self
            .post(
                "/v1/changes",
                &Append {
                    stream,
                    after,
                    data,
                },
            )
            .await?;
        Ok(serde_json::from_slice::<Appended>(&answer)?.last)
    }

    /// Puts everything up to `upto` in one full copy, and clears those changes.
    pub async fn send_copy(
        &self,
        keyring: &Keyring,
        stream: Stream,
        upto: u64,
        all: &[u8],
    ) -> Result<()> {
        let locked = keyring.of(stream).lock_copy(stream, upto, all);
        let mut parts = 0;
        for part in locked.chunks(MOST_PART) {
            let path = format!("/v1/copy/{stream}/{upto}/{parts}");
            self.call(reqwest::Method::PUT, &path, part.to_vec())
                .await?;
            parts += 1;
        }
        self.post(
            "/v1/copy",
            &NewCopy {
                stream,
                copy: Copy { upto, parts },
            },
        )
        .await?;
        Ok(())
    }

    /// Removes a device and gives back the new keyring, which it never sees. `known` is this device's
    /// own list of who is in, so that the service can't slip someone else in here.
    pub async fn remove(
        &self,
        keyring: &Keyring,
        device: &str,
        known: &Members,
    ) -> Result<Keyring> {
        let mut new = keyring.clone();
        new.renew();
        let mut keyrings = vec![];
        for d in known.devices.iter().filter(|d| d.id() != device) {
            keyrings.push(For {
                id: d.id(),
                keyring: Locked(new.lock_to(d)?),
            });
        }
        keyrings.push(For {
            id: known.recovery.id(),
            keyring: Locked(new.lock_to(&known.recovery)?),
        });
        for c in &known.connections {
            keyrings.push(For {
                id: c.id.clone(),
                keyring: Locked(new.shared.lock_to(&c.lockbox)?),
            });
        }
        self.post(
            "/v1/devices/remove",
            &Remove {
                device: device.into(),
                keyrings,
            },
        )
        .await?;
        Ok(new)
    }

    /// Who is behind the code an AI service shows. Ask the person before [`Client::let_in`].
    pub async fn asking(&self, code: &str) -> Result<Asking> {
        self.get(&format!("/v1/asking/{}", text::tidy(code)?)).await
    }

    /// Gives an AI service the shared tasks, and nothing else.
    pub async fn let_in(
        &self,
        code: &str,
        asking: &Asking,
        keyring: &Keyring,
    ) -> Result<Connection> {
        let keyring = Locked(keyring.shared.lock_to(&asking.lockbox)?);
        let path = format!("/v1/asking/{}", text::tidy(code)?);
        Ok(serde_json::from_slice(
            &self
                .post(
                    &path,
                    &Approve {
                        keyring,
                        proof: None,
                    },
                )
                .await?,
        )?)
    }

    /// Tells the service where the person is, such as America/Los_Angeles. Only AI services need it.
    pub async fn set_zone(&self, zone: &str) -> Result<()> {
        let body = serde_json::to_vec(&Zone { zone: zone.into() })?;
        self.call(reqwest::Method::PUT, "/v1/zone", body)
            .await
            .map(drop)
    }

    /// Puts an AI service out at once.
    pub async fn disconnect(&self, connection: &str) -> Result<()> {
        self.delete(&format!("/v1/connections/{connection}")).await
    }

    /// Turns sync off everywhere and deletes everything the service has.
    pub async fn forget(&self) -> Result<()> {
        self.delete("/v1/space").await
    }
}
