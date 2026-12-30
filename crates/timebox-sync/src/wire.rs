//! What devices and the service send each other.
use serde::{Deserialize, Serialize};

use crate::{text, Answer, Public, Stream};

/// The most one change batch may weigh, locked. DynamoDB takes 400 KB with the rest of the row.
pub const MOST_CHANGE: usize = 300_000;
/// The most one part of a full copy may weigh.
pub const MOST_PART: usize = 3_000_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Locked(#[serde(with = "text::bytes")] pub Vec<u8>);

#[derive(Debug, Serialize, Deserialize)]
pub struct NewSpace {
    pub device: Public,
    pub keyring: Locked,
    pub recovery: Public,
    pub recovery_keyring: Locked,
    /// For whoever has the recovery code: these are the person's keys.
    pub proof: Locked,
    /// Even if the account this device signed in with already has synced devices. They go on without it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over: bool,
}

/// Which accounts a person can sign in with here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ways {
    pub apple: bool,
    pub google: bool,
}

/// What the browser came back with.
#[derive(Debug, Serialize, Deserialize)]
pub struct SignIn {
    pub code: String,
    pub verifier: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Account {
    /// Nothing is synced under it yet.
    New,
    /// It has devices that can let this one in.
    Syncing,
    /// This device was in already, and others can now find it through the account.
    Here,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedIn {
    /// The address, when Apple or Google gave one. The service does not keep it.
    #[serde(default)]
    pub email: Option<String>,
    pub account: Account,
}

/// A signed-in device that wants to be let in. See [`crate::Asker`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ask {
    pub device: Public,
    #[serde(with = "text::key")]
    pub promise: [u8; 32],
    #[serde(default)]
    pub answer: Option<Answer>,
    #[serde(default)]
    pub told: Option<Told>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Told {
    #[serde(with = "text::key")]
    pub nonce: [u8; 32],
    /// What the device is called, locked to the answer.
    pub name: Locked,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Asks {
    pub asks: Vec<Ask>,
    /// The kinds of account that lead here, such as `google`.
    pub accounts: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Append {
    pub stream: Stream,
    /// The last number this device has read.
    pub after: u64,
    pub data: Locked,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Appended {
    pub last: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Change {
    pub number: u64,
    pub data: Locked,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Changes {
    pub changes: Vec<Change>,
    /// The newest number there is. When it is past the last change here, ask again.
    pub last: u64,
    /// The changes asked for were cleared: read the full copy first.
    pub copy: bool,
    /// How long to wait before asking again, at least.
    pub wait: u32,
    /// A signed-in device wants to be let in.
    #[serde(default)]
    pub asking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub upto: u64,
    pub parts: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NewCopy {
    pub stream: Stream,
    #[serde(flatten)]
    pub copy: Copy,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Link {
    pub device: Public,
    /// The code's name at the service, which says nothing about the code.
    pub find: String,
    /// Made with the code, for these exact keys.
    pub seal: Locked,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Approve {
    pub keyring: Locked,
    /// For a new device or the recovery code: these are the person's keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<Locked>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct For {
    /// A device's id, or an AI connection's.
    pub id: String,
    pub keyring: Locked,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Remove {
    pub device: String,
    /// The new keyring, locked to everyone who stays. AI connections get only the shared keys.
    pub keyrings: Vec<For>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Members {
    pub devices: Vec<Public>,
    pub recovery: Public,
    pub connections: Vec<Connection>,
}

/// An AI service the person let in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    #[serde(with = "text::key")]
    pub lockbox: [u8; 32],
    /// Seconds since 1970.
    pub since: i64,
}

/// An AI service that is asking to be let in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asking {
    pub name: String,
    /// Where the answer goes, such as claude.ai.
    pub site: String,
    #[serde(with = "text::key")]
    pub lockbox: [u8; 32],
}

/// So that an AI's "Friday at three" is the person's.
#[derive(Debug, Serialize, Deserialize)]
pub struct Zone {
    /// Such as America/Los_Angeles.
    pub zone: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Problem {
    pub error: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<u64>,
}
