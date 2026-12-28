//! The local models that Turtlebox apps share. [`Local`] is what the app holds for each: it says
//! whether the model is here, downloads it, and answers or listens. [`mail`] is what is asked. Everything stays on this
//! computer. Without the `llama` feature there is no engine and [`Local::problem`] says so.
mod download;
#[cfg(feature = "llama")]
mod llama;
mod local;
pub mod mail;
mod shared;

pub use local::{Local, Status};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("stopped")]
    Cancelled,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The model could not answer this one question. Others may still work.
    #[error("{0}")]
    Answer(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A model file every Turtlebox app knows by the same name. Same entries as CeeVee's catalog.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Model {
    pub file: String,
    pub size_bytes: u64,
    pub min_ram_gb: u64,
    pub url: String,
    /// Lowercase hex.
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub prompt: String,
    /// GBNF the answer has to follow.
    pub grammar: Option<&'static str>,
    pub max_tokens: u32,
    pub temperature: f32,
}

/// How many samples a second [`Ears`] take.
pub const HERTZ: u32 = 16_000;

/// Turns speech into text.
pub trait Ears: Send {
    fn hear(&mut self, sound: &[f32]) -> Result<String>;
}

pub trait Engine: Send {
    fn generate(&mut self, req: &Request) -> Result<String>;
}
