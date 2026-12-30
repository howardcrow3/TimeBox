use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{text, Error, Result, Stream};

const NONCE: usize = 24;

pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    // Without randomness there is no safe way to go on.
    getrandom::fill(&mut out).expect("the system gave no random bytes");
    out
}

fn derive(secret: &[u8], salt: &[u8], about: &str) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(salt), secret)
        .expand(about.as_bytes(), out.as_mut())
        .expect("32 bytes is a valid length");
    out
}

/// Locks `plain`. `about` is not hidden, but opening fails unless it is the same.
pub fn lock(key: &[u8; 32], about: &[u8], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE] = random();
    let sealed = XChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: about,
            },
        )
        .expect("it fits in memory, so it can be locked");
    [nonce.as_slice(), &sealed].concat()
}

pub fn open(key: &[u8; 32], about: &[u8], locked: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if locked.len() < NONCE {
        return Err(Error::Locked);
    }
    let (nonce, sealed) = locked.split_at(NONCE);
    XChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: sealed,
                aad: about,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Locked)
}

/// A key pair that things can be locked to by anyone who has the public half.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Lockbox([u8; 32]);

impl Lockbox {
    pub fn new() -> Self {
        Self(random())
    }

    pub fn from_bytes(secret: [u8; 32]) -> Self {
        Self(secret)
    }

    pub fn secret(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn public(&self) -> [u8; 32] {
        PublicKey::from(&StaticSecret::from(self.0)).to_bytes()
    }

    /// What only the owners of these two lockboxes can work out.
    fn with(&self, theirs: &[u8; 32], salt: &[u8], about: &str) -> Result<Zeroizing<[u8; 32]>> {
        let shared = StaticSecret::from(self.0).diffie_hellman(&PublicKey::from(*theirs));
        if !shared.was_contributory() {
            return Err(Error::Locked);
        }
        Ok(derive(shared.as_bytes(), salt, about))
    }

    pub fn open(&self, about: &str, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let (theirs, sealed) = locked.split_first_chunk::<32>().ok_or(Error::Locked)?;
        let salt = [theirs.as_slice(), &self.public()].concat();
        let key = self.with(theirs, &salt, "timebox lock to")?;
        open(&key, about.as_bytes(), sealed)
    }
}

impl Default for Lockbox {
    fn default() -> Self {
        Self::new()
    }
}

pub fn lock_to(public: &[u8; 32], about: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let mine = Lockbox::new();
    let salt = [mine.public().as_slice(), public].concat();
    let key = mine.with(public, &salt, "timebox lock to")?;
    Ok([
        mine.public().as_slice(),
        &lock(&key, about.as_bytes(), plain),
    ]
    .concat())
}

/// What the service and other devices know about a device.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Public {
    #[serde(with = "text::key")]
    pub sign: [u8; 32],
    #[serde(with = "text::key", rename = "box")]
    pub lockbox: [u8; 32],
}

impl Public {
    /// How the service names the device.
    pub fn id(&self) -> String {
        text::encode(&self.sign)
    }
}

/// What a new device shows and the person types on one that is in. The service never sees it, so it can
/// neither pass off a device of its own as the new one, nor keys of its own as the person's.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct LinkCode([u8; 10]);

impl LinkCode {
    pub fn new() -> Self {
        Self(random())
    }

    pub fn code(&self) -> String {
        text::groups(&self.0)
    }

    pub fn from_code(code: &str) -> Result<Self> {
        let all = text::ungroup(code)?;
        Ok(Self(all.try_into().map_err(|_| Error::Malformed)?))
    }

    /// What the service files it under.
    pub fn find(&self) -> String {
        text::encode(&*derive(&self.0, b"timebox link", "find"))
    }

    pub fn seal(&self, device: &Public) -> Vec<u8> {
        lock(
            &derive(&self.0, b"timebox link", "device"),
            &about(device),
            b"",
        )
    }

    /// Whether the device that shows this code has these keys.
    pub fn fits(&self, device: &Public, seal: &[u8]) -> bool {
        let key = derive(&self.0, b"timebox link", "device");
        open(&key, &about(device), seal).is_ok()
    }

    /// For [`Keyring::vouch`].
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        derive(&self.0, b"timebox link", "keyring")
    }
}

impl Default for LinkCode {
    fn default() -> Self {
        Self::new()
    }
}

fn about(device: &Public) -> Vec<u8> {
    [device.sign, device.lockbox].concat()
}

/// What a signed-in device needs to be let in with a press instead of a typed code. It first sends
/// [`Asker::promise`], then gets an [`Answer`], and only then tells its nonce. By then nobody, the
/// service included, can choose the number that both devices show.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Asker([u8; 32]);

/// From the devices that are in. They all give the same one, because it is made from the keyring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(with = "text::key", rename = "box")]
    pub lockbox: [u8; 32],
    #[serde(with = "text::key")]
    pub nonce: [u8; 32],
}

impl Asker {
    pub fn new() -> Self {
        Self(random())
    }

    pub fn nonce(&self) -> [u8; 32] {
        self.0
    }

    pub fn promise(&self, device: &Public) -> [u8; 32] {
        promise(device, &self.0)
    }

    /// For [`Keyring::vouched`]. Good only if the person saw the same number on both devices.
    pub fn secret(&self, device: &Device, answer: &Answer) -> Result<Zeroizing<[u8; 32]>> {
        let all = agreed(&device.public(), &self.0, answer);
        device.lockbox.with(&answer.lockbox, &all, ASK_KEYRING)
    }
}

impl Default for Asker {
    fn default() -> Self {
        Self::new()
    }
}

const ASK_KEYRING: &str = "timebox ask keyring";

pub fn promise(device: &Public, nonce: &[u8; 32]) -> [u8; 32] {
    Sha256::digest([b"timebox promise".as_slice(), nonce, &about(device)].concat()).into()
}

fn agreed(device: &Public, nonce: &[u8; 32], answer: &Answer) -> [u8; 32] {
    let all = [
        b"timebox agreed".as_slice(),
        &about(device),
        nonce,
        &answer.lockbox,
        &answer.nonce,
    ];
    Sha256::digest(all.concat()).into()
}

/// Six digits that are the same on both devices when nobody is in between.
pub fn number(device: &Public, nonce: &[u8; 32], answer: &Answer) -> String {
    let all = derive(&agreed(device, nonce, answer), b"timebox ask", "number");
    let n = all[..8].iter().fold(0u64, |n, b| n << 8 | u64::from(*b)) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// A device's own keys. `to_text` is for the system keychain only.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Device {
    sign: [u8; 32],
    lockbox: Lockbox,
}

impl Device {
    pub fn new() -> Self {
        Self {
            sign: random(),
            lockbox: Lockbox::new(),
        }
    }

    pub fn to_text(&self) -> Zeroizing<String> {
        let both = Zeroizing::new([self.sign, self.lockbox.0].concat());
        Zeroizing::new(text::encode(&both))
    }

    pub fn from_text(s: &str) -> Result<Self> {
        let both = Zeroizing::new(text::decode(s)?);
        let (sign, lockbox) = both.split_first_chunk::<32>().ok_or(Error::Malformed)?;
        let lockbox = lockbox.try_into().map_err(|_| Error::Malformed)?;
        Ok(Self {
            sign: *sign,
            lockbox: Lockbox(lockbox),
        })
    }

    pub fn public(&self) -> Public {
        Public {
            sign: SigningKey::from_bytes(&self.sign)
                .verifying_key()
                .to_bytes(),
            lockbox: self.lockbox.public(),
        }
    }

    pub fn open(&self, about: &str, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        self.lockbox.open(about, locked)
    }

    pub fn sign(&self, method: &str, path: &str, time: i64, body: &[u8]) -> String {
        let key = SigningKey::from_bytes(&self.sign);
        text::encode(&key.sign(&signed(method, path, time, body)).to_bytes())
    }
}

impl Default for Device {
    fn default() -> Self {
        Self::new()
    }
}

fn signed(method: &str, path: &str, time: i64, body: &[u8]) -> Vec<u8> {
    let head = format!("timebox request\n{method}\n{path}\n{time}\n");
    [head.as_bytes(), &Sha256::digest(body)].concat()
}

/// Whether the device named `id` signed this request.
pub fn verify(id: &str, method: &str, path: &str, time: i64, body: &[u8], sign: &str) -> bool {
    let check = || -> Option<()> {
        let key: [u8; 32] = text::decode(id).ok()?.try_into().ok()?;
        let sign: [u8; 64] = text::decode(sign).ok()?.try_into().ok()?;
        VerifyingKey::from_bytes(&key)
            .ok()?
            .verify_strict(
                &signed(method, path, time, body),
                &Signature::from_bytes(&sign),
            )
            .ok()
    };
    check().is_some()
}

/// The way back in after losing every device. Whoever has it can read everything.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Recovery([u8; 16]);

impl Recovery {
    pub fn new() -> Self {
        Self(random())
    }

    pub fn code(&self) -> Zeroizing<String> {
        let check = Sha256::digest([b"timebox recovery".as_slice(), &self.0].concat());
        Zeroizing::new(text::groups(&[self.0.as_slice(), &check[..4]].concat()))
    }

    /// The last letters are a check, so a typing mistake is noticed here.
    pub fn from_code(code: &str) -> Result<Self> {
        let all = Zeroizing::new(text::ungroup(code)?);
        let (secret, _) = all.split_first_chunk::<16>().ok_or(Error::Malformed)?;
        let found = Self(*secret);
        let same = text::ungroup(&found.code())? == *all;
        same.then_some(found).ok_or(Error::Malformed)
    }

    /// For [`Keyring::vouch`].
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        derive(&self.0, b"timebox recovery", "keyring")
    }

    pub fn device(&self) -> Device {
        let part = |about| *derive(&self.0, b"timebox recovery", about);
        Device {
            sign: part("sign"),
            lockbox: Lockbox(part("lockbox")),
        }
    }
}

impl Default for Recovery {
    fn default() -> Self {
        Self::new()
    }
}

/// The keys of one stream, oldest first.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Keys(#[serde(with = "text::keys")] Vec<[u8; 32]>);

impl Keys {
    pub fn new() -> Self {
        Self(vec![random()])
    }

    /// Adds a key that nobody has yet. Older ones stay, to open what is already there.
    pub fn renew(&mut self) {
        self.0.push(random());
    }

    fn lock(&self, about: &str, plain: &[u8]) -> Vec<u8> {
        let newest = self.0.len() - 1;
        let number = u16::try_from(newest).expect("fewer than 65,536 removed devices");
        let sealed = lock(&self.0[newest], about.as_bytes(), plain);
        [number.to_be_bytes().as_slice(), &sealed].concat()
    }

    fn open(&self, about: &str, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let (number, sealed) = locked.split_first_chunk::<2>().ok_or(Error::Locked)?;
        let key = self.0.get(usize::from(u16::from_be_bytes(*number)));
        open(key.ok_or(Error::NewerKey)?, about.as_bytes(), sealed)
    }

    pub fn lock_change(&self, stream: Stream, plain: &[u8]) -> Vec<u8> {
        self.lock(&format!("change {stream}"), plain)
    }

    pub fn open_change(&self, stream: Stream, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        self.open(&format!("change {stream}"), locked)
    }

    pub fn lock_copy(&self, stream: Stream, upto: u64, plain: &[u8]) -> Vec<u8> {
        self.lock(&format!("copy {stream} {upto}"), plain)
    }

    pub fn open_copy(
        &self,
        stream: Stream,
        upto: u64,
        locked: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        self.open(&format!("copy {stream} {upto}"), locked)
    }

    /// For an AI connection: only this stream's keys.
    pub fn lock_to(&self, public: &[u8; 32]) -> Result<Vec<u8>> {
        lock_to(public, "keys", &Zeroizing::new(serde_json::to_vec(self)?))
    }

    pub fn unlock(lockbox: &Lockbox, locked: &[u8]) -> Result<Self> {
        Self::checked(serde_json::from_slice(&lockbox.open("keys", locked)?)?)
    }

    fn checked(self) -> Result<Self> {
        if self.0.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(self)
    }
}

impl Default for Keys {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything a device needs to read and write both streams.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyring {
    pub private: Keys,
    pub shared: Keys,
}

impl Keyring {
    pub fn of(&self, stream: Stream) -> &Keys {
        match stream {
            Stream::Private => &self.private,
            Stream::Shared => &self.shared,
        }
    }

    pub fn renew(&mut self) {
        self.private.renew();
        self.shared.renew();
    }

    /// The same on every device for as long as sync is on, whoever leaves.
    pub fn mail_key(&self) -> Zeroizing<[u8; 32]> {
        derive(&self.private.0[0], b"timebox mail", "mail key")
    }

    fn asked(&self) -> Lockbox {
        Lockbox(*derive(&self.private.0[0], b"timebox ask", "lockbox"))
    }

    /// Whoever collects many of these can look for one that gives a chosen number, so don't answer
    /// without end.
    pub fn answer(&self, device: &Public, promise: &[u8; 32]) -> Answer {
        let salt = [promise.as_slice(), &about(device)].concat();
        Answer {
            lockbox: self.asked().public(),
            nonce: *derive(&self.private.0[0], &salt, "timebox ask answer"),
        }
    }

    /// The other half of [`Asker::secret`], for [`Keyring::vouch`].
    pub fn asker(&self, device: &Public, nonce: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
        let answer = self.answer(device, &promise(device, nonce));
        let all = agreed(device, nonce, &answer);
        self.asked().with(&device.lockbox, &all, ASK_KEYRING)
    }

    pub fn open_name(&self, locked: &[u8]) -> Result<String> {
        let name = self.asked().open("name", locked)?;
        String::from_utf8(name.to_vec()).map_err(|_| Error::Malformed)
    }

    /// Whether this is `old` with nothing taken away. The service can't make one that is, so a device
    /// that is in must take no other from [`crate::Client::keyring`].
    pub fn follows(&self, old: &Self) -> bool {
        self.private.0.starts_with(&old.private.0) && self.shared.0.starts_with(&old.shared.0)
    }

    /// Proof, for someone who knows `secret` but none of the keys yet, that this is the person's keyring.
    /// It is about the first keys, which never change, so it stays good when newer ones are added.
    pub fn vouch(&self, secret: &[u8; 32]) -> Vec<u8> {
        lock(secret, &self.first(), b"")
    }

    pub fn vouched(&self, secret: &[u8; 32], proof: &[u8]) -> Result<()> {
        open(secret, &self.first(), proof).map(drop)
    }

    fn first(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new([self.private.0[0], self.shared.0[0]].concat())
    }

    /// For the system keychain only.
    pub fn to_text(&self) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(serde_json::to_string(self)?))
    }

    pub fn from_text(s: &str) -> Result<Self> {
        let found: Self = serde_json::from_str(s)?;
        Ok(Self {
            private: found.private.checked()?,
            shared: found.shared.checked()?,
        })
    }

    pub fn lock_to(&self, device: &Public) -> Result<Vec<u8>> {
        lock_to(&device.lockbox, "keyring", self.to_text()?.as_bytes())
    }

    pub fn unlock(device: &Device, locked: &[u8]) -> Result<Self> {
        let plain = device.open("keyring", locked)?;
        Self::from_text(std::str::from_utf8(&plain).map_err(|_| Error::Malformed)?)
    }
}
