//! Keeps this device's tasks the same as those on the person's other devices. `timebox-core` knows what
//! changed, `timebox-sync` locks it and moves it, and this decides what goes when.
//!
//! The device's own keys are the caller's to keep, in the system keychain. Everything else is in the
//! database under settings that start with [`SETTINGS`]; the keyring there is locked to the device.
//! Calls must not run at the same time as each other.
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use timebox_core::{Change, Member, Scope, Store, StoreError};
pub use timebox_sync::wire::{Account, Asking, SignedIn, Ways};
use timebox_sync::wire::{Ask, Connection, Members};
use timebox_sync::{
    number as shown, promise, text, Answer, Asker, Client, Keyring, Public, Recovery, Stream,
};
pub use timebox_sync::{Device, Error as Problem};

const SETTINGS: &str = "sync:";
const KEYRING: &str = "sync:keyring";
const ZONE: &str = "sync:zone";
/// The most one batch weighs. The service takes 300,000 bytes with the lock around it.
const BATCH: usize = 250_000;
/// Changes after which a full copy takes their place.
const COPY_AFTER: u64 = 300;
/// One from further ahead comes from a wrong clock, and would win over everything after it.
const AHEAD: i64 = 86_400_000;

/// The day and how many times this device answered on it.
const ANSWERS: &str = "sync:answers";
/// The service could look for a chosen number among many answers, so it does not get many.
const MOST_ANSWERS: u32 = 20;

const DEVICE: &str = "device";
const RECOVERY: &str = "recovery";
const AI: &str = "ai";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Sync(#[from] timebox_sync::Error),
    /// This device was removed, or sync was ended on another one. Its tasks stay.
    #[error("Sync was turned off for this device. Its tasks are still here.")]
    Out,
    #[error("Sync is not on.")]
    Off,
    #[error("The keys TimeBox sync sent are not yours, so nothing was synced.")]
    Keys,
    #[error("Your devices changed a moment ago. Try again.")]
    Changed,
    #[error("That device is not asking any more. Sign in on it again.")]
    Gone,
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Sync(e.into())
    }
}

type Result<T> = std::result::Result<T, Error>;

/// How one round went.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Round {
    /// Something here is different now.
    pub changed: bool,
    /// Seconds before asking for news again, at least.
    pub wait: u32,
    /// Texts too long to sync. They stay on this device only.
    pub left_out: usize,
    /// A device wants to be let in: see [`Devices::wanting`].
    pub asking: bool,
}

/// A signed-in device on its way in. Lost when the app closes, and then the person signs in again.
pub struct Joining {
    asker: Asker,
    answer: Option<Answer>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Join {
    /// None of the other devices has noticed yet.
    Waiting,
    /// What both devices show.
    Number(String),
    /// Someone pressed No, or it took too long.
    Over,
}

/// A device that wants to be let in here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanting {
    pub id: String,
    pub name: String,
    pub number: String,
}

pub struct Devices<'a> {
    client: Client,
    store: &'a Mutex<Store>,
    /// What this device is called.
    name: String,
}

fn setting(stream: Stream, what: &str) -> String {
    format!("{SETTINGS}{stream}:{what}")
}

fn scope(stream: Stream) -> Scope {
    match stream {
        Stream::Private => Scope::Private,
        Stream::Shared => Scope::Shared,
    }
}

fn number<T: std::str::FromStr>(store: &Store, name: &str) -> Result<Option<T>> {
    Ok(store.setting(name)?.and_then(|v| v.parse().ok()))
}

fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

fn refused(e: &timebox_sync::Error, wanted: u16) -> bool {
    matches!(e, timebox_sync::Error::Refused { status, .. } if *status == wanted)
}

/// Splits changes into batches the service takes. Counts the ones that are too big for any.
fn batches(changes: &[Change]) -> Result<(Vec<Vec<u8>>, usize)> {
    let (mut out, mut left_out): (Vec<Vec<u8>>, _) = (vec![], 0);
    for c in changes {
        let one = serde_json::to_vec(c)?;
        if one.len() + 2 > BATCH {
            left_out += 1;
            continue;
        }
        match out.last_mut().filter(|b| b.len() + one.len() + 2 <= BATCH) {
            Some(batch) => batch.push(b','),
            None => out.push(vec![b'[']),
        }
        if let Some(batch) = out.last_mut() {
            batch.extend(one);
        }
    }
    out.iter_mut().for_each(|b| b.push(b']'));
    Ok((out, left_out))
}

/// What to show about an ask, when its device keeps the promise it made before it had the answer.
fn wants(keyring: &Keyring, ask: &Ask) -> Option<Wanting> {
    let told = ask.told.as_ref()?;
    if promise(&ask.device, &told.nonce) != ask.promise {
        return None;
    }
    let name = keyring.open_name(&told.name.0).ok()?;
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    // Its own answer, not what the service says was answered.
    let answer = keyring.answer(&ask.device, &ask.promise);
    Some(Wanting {
        id: ask.device.id(),
        name,
        number: shown(&ask.device, &told.nonce, &answer),
    })
}

/// Whether this database is kept in sync.
pub fn is_on(store: &Store) -> std::result::Result<bool, StoreError> {
    Ok(store.setting(KEYRING)?.is_some())
}

/// Whether something changed here that the other devices don't have.
pub fn waiting(store: &Store) -> std::result::Result<bool, StoreError> {
    for stream in [Stream::Private, Stream::Shared] {
        let sent = store.setting(&setting(stream, "sent"))?;
        let Some(sent) = sent.and_then(|s| s.parse().ok()) else {
            return Ok(true);
        };
        if !store.outgoing(scope(stream), sent)?.0.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Turns sync off here and nowhere else. The tasks stay.
pub fn forget(store: &Store) -> std::result::Result<(), StoreError> {
    store.clear_settings(SETTINGS)?;
    store.forget_members()
}

impl<'a> Devices<'a> {
    pub fn new(site: &str, device: Device, store: &'a Mutex<Store>, name: &str) -> Result<Self> {
        Ok(Self {
            client: Client::new(site, device)?,
            store,
            name: name.into(),
        })
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn me(&self) -> Public {
        self.client.device().public()
    }

    fn keyring(&self) -> Result<Keyring> {
        let kept = self.store().setting(KEYRING)?.ok_or(Error::Off)?;
        Ok(Keyring::unlock(
            self.client.device(),
            &text::decode(&kept)?,
        )?)
    }

    fn keep(&self, keyring: &Keyring) -> Result<()> {
        let locked = text::encode(&keyring.lock_to(&self.me())?);
        Ok(self.store().set_setting(KEYRING, &locked)?)
    }

    /// Everything here counts as new to the others from now on.
    fn join(&self, keyring: &Keyring) -> Result<()> {
        {
            let store = self.store();
            forget(&store)?;
            store.sync_as(&self.me().id(), keyring.mail_key().as_ref())?;
        }
        self.keep(keyring)
    }

    /// Turns sync on, for the first device. Gives back the recovery code, which can't be shown again.
    pub async fn start(&self) -> Result<String> {
        let on = match self.client.start().await {
            // It was on and this device never heard so. Nothing was synced yet.
            Err(e) if refused(&e, 409) => {
                self.client.forget().await?;
                self.client.start().await?
            }
            r => r?,
        };
        self.started(on)
    }

    /// Like [`Devices::start`], for a device that signed in. `over`: also if other devices already sync
    /// under that account.
    pub async fn start_signed_in(&self, over: bool) -> Result<String> {
        self.started(self.client.begin(over).await?)
    }

    fn started(&self, (keyring, recovery): (Keyring, Recovery)) -> Result<String> {
        self.join(&keyring)?;
        let (me, back) = (self.me(), recovery.device().public());
        let store = self.store();
        store.add_member(&me.id(), DEVICE, &self.name, &serde_json::to_string(&me)?)?;
        store.add_member(&back.id(), RECOVERY, "", &serde_json::to_string(&back)?)?;
        Ok(recovery.code().to_string())
    }

    pub async fn ways(&self) -> Result<Ways> {
        Ok(self.client.ways().await?)
    }

    pub fn sign_in_at(&self, way: &str, back: &str, challenge: &str, state: &str) -> String {
        self.client.sign_in_at(way, back, challenge, state)
    }

    /// With what the browser came back with. A device that is not in needs keys that were never used.
    pub async fn sign_in(&self, code: &str, verifier: &str) -> Result<SignedIn> {
        Ok(self.client.sign_in(code.into(), verifier.into()).await?)
    }

    /// Asks the other devices of the account, after [`Account::Syncing`].
    pub async fn want_in(&self) -> Result<Joining> {
        let asker = Asker::new();
        self.client.ask(&asker).await?;
        Ok(Joining {
            asker,
            answer: None,
        })
    }

    /// Ask this now and then, until the person has seen the number.
    pub async fn joining(&self, j: &mut Joining) -> Result<Join> {
        let answer = match self.client.answered().await {
            Err(e) if refused(&e, 404) => {
                // Letting in ends the ask too, and the person can do that before looking here.
                let Some(answer) = &j.answer else {
                    return Ok(Join::Over);
                };
                match self.client.allowed(&j.asker, answer).await {
                    Err(e) if refused(&e, 403) => return Ok(Join::Over),
                    _ => None,
                }
            }
            r => r?,
        };
        if j.answer.is_none() {
            let Some(answer) = answer else {
                return Ok(Join::Waiting);
            };
            // Only the first one counts, so it is kept before the nonce is out.
            let answer = j.answer.insert(answer);
            self.client.tell(&j.asker, answer, &self.name).await?;
        }
        Ok(match &j.answer {
            Some(a) => Join::Number(shown(&self.me(), &j.asker.nonce(), a)),
            None => Join::Waiting,
        })
    }

    /// After the person said that both devices show the same number. `None` until the other one has let
    /// this one in, and then whether it did.
    pub async fn join_in(&self, j: &Joining) -> Result<Option<bool>> {
        let answer = j.answer.as_ref().ok_or(Error::Changed)?;
        // First whether the ask is still open, because letting in ends it too.
        let open = match self.client.answered().await {
            Err(e) if refused(&e, 404) || refused(&e, 403) => false,
            r => r.map(|_| true)?,
        };
        match self.client.allowed(&j.asker, answer).await {
            Err(e) if refused(&e, 403) => Ok((!open).then_some(false)),
            Err(timebox_sync::Error::Locked) => Err(Error::Keys),
            r => {
                self.join(&r?)?;
                Ok(Some(true))
            }
        }
    }

    fn may_answer(&self) -> Result<bool> {
        let store = self.store();
        let today = now() / 86_400_000;
        let kept = store.setting(ANSWERS)?.unwrap_or_default();
        let (day, n) = kept.split_once(' ').unwrap_or_default();
        let n: u32 = if day == today.to_string() {
            n.parse().unwrap_or_default()
        } else {
            0
        };
        if n >= MOST_ANSWERS {
            return Ok(false);
        }
        store.set_setting(ANSWERS, &format!("{today} {}", n + 1))?;
        Ok(true)
    }

    /// The kinds of account that lead here, and who wants to be let in. The person has to see the same
    /// number there.
    pub async fn wanting(&self) -> Result<(Vec<String>, Vec<Wanting>)> {
        let keyring = self.keyring()?;
        let got = self.client.asks().await?;
        let mut out = vec![];
        for ask in &got.asks {
            if let Some(w) = wants(&keyring, ask) {
                out.push(w);
            } else if ask.answer.is_none() && self.may_answer()? {
                let answer = keyring.answer(&ask.device, &ask.promise);
                match self.client.answer(ask, &answer).await {
                    // Another device was first, or it left.
                    Err(e) if refused(&e, 409) || refused(&e, 404) => {}
                    r => r?,
                }
            }
        }
        Ok((got.accounts, out))
    }

    /// Lets in the device the person was shown, number and all.
    pub async fn allow(&self, shown: &Wanting) -> Result<()> {
        let keyring = self.keyring()?;
        let asks = self.client.asks().await?.asks;
        let ask = asks
            .iter()
            .find(|a| wants(&keyring, a).as_ref() == Some(shown))
            .ok_or(Error::Gone)?;
        self.client.allow(ask, &keyring).await?;
        let keys = serde_json::to_string(&ask.device)?;
        self.store()
            .add_member(&shown.id, DEVICE, &shown.name, &keys)?;
        self.round().await.map(drop)
    }

    pub async fn refuse(&self, id: &str) -> Result<()> {
        Ok(self.client.refuse(id).await?)
    }

    /// Asks to be let in, with keys that were never used before. The person types this code on a device
    /// that is in, within 10 minutes. Nobody else may see it.
    pub async fn ask(&self) -> Result<String> {
        Ok(self.client.ask_link().await?)
    }

    /// Whether another device has let this one in. From then on [`Devices::round`] works.
    pub async fn let_in(&self, code: &str) -> Result<bool> {
        match self.client.linked(code).await {
            Err(e) if refused(&e, 403) => Ok(false),
            r => {
                self.join(&r?)?;
                Ok(true)
            }
        }
    }

    /// Lets this device in with the recovery code alone.
    pub async fn recover(&self, code: &str) -> Result<()> {
        let keyring = self.client.recover(code).await?;
        self.join(&keyring)
    }

    /// Gets what is new and sends what changed here.
    pub async fn round(&self) -> Result<Round> {
        let mut keyring = self.keyring()?;
        let mut round = Round::default();
        for stream in [Stream::Private, Stream::Shared] {
            let one = match self.stream(&keyring, stream).await {
                // A device was removed on another one.
                Err(Error::Sync(timebox_sync::Error::NewerKey)) => {
                    let new = self.client.keyring().await?;
                    if !new.follows(&keyring) {
                        return Err(Error::Keys);
                    }
                    self.keep(&new)?;
                    keyring = new;
                    self.stream(&keyring, stream).await
                }
                r => r,
            };
            let one = one.map_err(|e| match e {
                Error::Sync(e) if refused(&e, 403) => Error::Out,
                e => e,
            })?;
            round.changed |= one.changed;
            round.left_out += one.left_out;
            round.wait = one.wait;
            round.asking |= one.asking;
        }
        self.zone().await?;
        Ok(round)
    }

    async fn stream(&self, keyring: &Keyring, stream: Stream) -> Result<Round> {
        let mut round = Round::default();
        let (last_is, sent_is, copied_is) = (
            setting(stream, "last"),
            setting(stream, "sent"),
            setting(stream, "copied"),
        );
        // The first time everything goes, also what once came from other devices.
        let (first, mut last, mut sent) = {
            let store = self.store();
            let last: u64 = number(&store, &last_is)?.unwrap_or_default();
            match number(&store, &sent_is)? {
                Some(sent) => (vec![], last, sent),
                None => (
                    store.everything(scope(stream))?,
                    last,
                    store.outgoing(scope(stream), 0)?.1,
                ),
            }
        };
        let (mut waiting, left_out) = batches(&first)?;
        round.left_out = left_out;
        loop {
            let news = self.client.fetch(keyring, stream, last).await?;
            round.wait = news.wait;
            round.asking |= news.asking;
            let mut parts = vec![];
            for plain in news.copy.iter().chain(&news.changes) {
                let mut changes: Vec<Change> = serde_json::from_slice(plain)?;
                changes.retain(|c| c.at < now() + AHEAD);
                parts.push(changes);
            }
            {
                let store = self.store();
                for changes in &parts {
                    round.changed |= store.apply(changes)?;
                }
                last = news.last;
                store.set_setting(&last_is, &last.to_string())?;
                if news.copy.is_some() {
                    let upto = last - news.changes.len() as u64;
                    store.set_setting(&copied_is, &upto.to_string())?;
                }
                if stream == Stream::Private {
                    let me = self.me();
                    store.add_member(&me.id(), DEVICE, &self.name, &serde_json::to_string(&me)?)?;
                }
                let (new, upto) = store.outgoing(scope(stream), sent)?;
                let (new, left_out) = batches(&new)?;
                waiting.extend(new);
                round.left_out += left_out;
                sent = upto;
            }
            let mut behind = false;
            while let Some(batch) = waiting.first() {
                match self.client.send(keyring, stream, last, batch).await {
                    Ok(n) => {
                        last = n;
                        self.store().set_setting(&last_is, &last.to_string())?;
                        waiting.remove(0);
                    }
                    Err(timebox_sync::Error::Behind(_)) => {
                        behind = true;
                        break;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            if !behind {
                break;
            }
        }
        let copied: u64 = {
            let store = self.store();
            store.set_setting(&sent_is, &sent.to_string())?;
            number(&store, &copied_is)?.unwrap_or_default()
        };
        if last.saturating_sub(copied) >= COPY_AFTER {
            let all = serde_json::to_vec(&self.store().everything(scope(stream))?)?;
            match self.client.send_copy(keyring, stream, last, &all).await {
                // Another device made one first.
                Err(e) if refused(&e, 409) => {}
                r => r?,
            }
            self.store().set_setting(&copied_is, &last.to_string())?;
        }
        Ok(round)
    }

    /// Tells the service where the person is, so that an AI's "Friday at three" is theirs.
    async fn zone(&self) -> Result<()> {
        let Ok(zone) = iana_time_zone::get_timezone() else {
            return Ok(());
        };
        if self.store().setting(ZONE)?.as_deref() == Some(&zone) {
            return Ok(());
        }
        // One it does not know is no reason to stop. It is asked again only when the zone changes.
        match self.client.set_zone(&zone).await {
            Err(e) if !refused(&e, 400) => return Err(e.into()),
            _ => {}
        }
        Ok(self.store().set_setting(ZONE, &zone)?)
    }

    /// Lets in the device that shows `code`.
    pub async fn add(&self, code: &str) -> Result<()> {
        let new = self.client.approve_link(code, &self.keyring()?).await?;
        let keys = serde_json::to_string(&new)?;
        // It says its own name once it is in.
        self.store()
            .add_member(&new.id(), DEVICE, "New device", &keys)?;
        self.round().await.map(drop)
    }

    /// Who is in, by this device's own list. The service is only asked who left it.
    async fn known(&self) -> Result<Members> {
        let there = self.client.members().await?;
        let mine = self.store().members()?;
        let find = |id: &str| -> Result<&Member> {
            mine.iter().find(|m| m.id == id).ok_or(Error::Changed)
        };
        let keys = |id: String| -> Result<Public> { Ok(serde_json::from_str(&find(&id)?.keys)?) };
        let devices = there.devices.iter().map(|d| keys(d.id()));
        let recovery = mine.iter().find(|m| m.role == RECOVERY);
        let connections = there.connections.into_iter().map(|c| {
            let lockbox = text::decode(&find(&c.id)?.keys)?;
            let lockbox = lockbox
                .try_into()
                .map_err(|_| timebox_sync::Error::Malformed)?;
            Ok(Connection { lockbox, ..c })
        });
        Ok(Members {
            devices: devices.collect::<Result<_>>()?,
            recovery: serde_json::from_str(&recovery.ok_or(Error::Changed)?.keys)?,
            connections: connections.collect::<Result<_>>()?,
        })
    }

    /// Puts another device out. It keeps the tasks it has and hears nothing more.
    pub async fn remove(&self, device: &str) -> Result<()> {
        self.round().await?;
        let known = self.known().await?;
        if known.devices.iter().any(|d| d.id() == device) {
            let new = self.client.remove(&self.keyring()?, device, &known).await;
            self.keep(&new?)?;
        }
        self.store().remove_member(device)?;
        self.round().await.map(drop)
    }

    /// Turns sync off on this device. The last one to go deletes what the service has.
    pub async fn leave(&self) -> Result<()> {
        match self.round().await {
            Err(Error::Out) => return Ok(forget(&self.store())?),
            r => r?,
        };
        let known = self.known().await?;
        let me = self.me().id();
        if known.devices.len() < 2 {
            self.client.forget().await?;
        } else {
            self.store().remove_member(&me)?;
            let keyring = self.keyring()?;
            // Only this change: a whole round would put this device back on the list.
            self.last_words(&keyring).await?;
            self.client.remove(&keyring, &me, &known).await?;
        }
        Ok(forget(&self.store())?)
    }

    async fn last_words(&self, keyring: &Keyring) -> Result<()> {
        let (changes, mut last) = {
            let store = self.store();
            let sent = number(&store, &setting(Stream::Private, "sent"))?.unwrap_or_default();
            let last: u64 = number(&store, &setting(Stream::Private, "last"))?.unwrap_or_default();
            (store.outgoing(Scope::Private, sent)?.0, last)
        };
        for batch in batches(&changes)?.0 {
            for _ in 0..5 {
                match self
                    .client
                    .send(keyring, Stream::Private, last, &batch)
                    .await
                {
                    Err(timebox_sync::Error::Behind(n)) => last = n,
                    r => {
                        last = r?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Ends sync on every device and deletes everything the service has. The tasks stay where they are.
    pub async fn end(&self) -> Result<()> {
        match self.client.forget().await {
            Err(e) if !refused(&e, 403) => return Err(e.into()),
            _ => {}
        }
        Ok(forget(&self.store())?)
    }

    /// Who shows this code. Ask the person before [`Devices::connect`].
    pub async fn asking(&self, code: &str) -> Result<Asking> {
        Ok(self.client.asking(code).await?)
    }

    /// Gives an AI service the shared tasks, and nothing else.
    pub async fn connect(&self, code: &str, asking: &Asking) -> Result<()> {
        let keyring = self.keyring()?;
        let c = self.client.let_in(code, asking, &keyring).await?;
        // What the person was shown, not what the service answers now.
        let name = format!("{} ({})", asking.name, asking.site);
        self.store()
            .add_member(&c.id, AI, &name, &text::encode(&asking.lockbox))?;
        self.round().await.map(drop)
    }

    /// Puts an AI service out at once.
    pub async fn disconnect(&self, id: &str) -> Result<()> {
        match self.client.disconnect(id).await {
            Err(e) if !refused(&e, 404) => return Err(e.into()),
            _ => {}
        }
        self.store().remove_member(id)?;
        self.round().await.map(drop)
    }
}
