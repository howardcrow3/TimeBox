//! Locks changes and passes them between a person's devices. It moves bytes and knows nothing about
//! tasks. `docs/SYNC.md` has the whole picture.
#[cfg(feature = "client")]
mod client;
mod keys;
pub mod text;
pub mod wire;

use std::fmt;

#[cfg(feature = "client")]
pub use client::{Client, News};
pub use keys::{
    lock, lock_to, number, open, promise, random, verify, Answer, Asker, Device, Keyring, Keys,
    LinkCode, Lockbox, Public, Recovery,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The wrong key, or it was changed on the way.
    #[error("this could not be unlocked")]
    Locked,
    /// Another device renewed the keys: fetch the keyring and try again.
    #[error("this needs a newer key")]
    NewerKey,
    #[error("that code is not right")]
    Malformed,
    /// Others came first: read up to this number and try again.
    #[error("there are newer changes")]
    Behind(u64),
    /// The service said no. The text is for the person.
    #[error("{message}")]
    Refused { status: u16, message: String },
    #[error("TimeBox sync could not be reached")]
    Offline,
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Malformed
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    /// Only the person's devices can open it.
    Private,
    /// Tasks shared with an AI. The service can open it while an AI asks.
    Shared,
}

impl fmt::Display for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Private => "private",
            Self::Shared => "shared",
        })
    }
}

#[cfg(test)]
mod tests;
