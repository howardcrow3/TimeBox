//! Sign in with Google and read-only Gmail, carried over from CeeVee's `ceevee-google`.
//!
//! The only Gmail permission asked for is `gmail.readonly`, which Google restricts: until Google has
//! verified the app, only listed test users can sign in, and each sign-in lasts a week.
mod gmail;
mod oauth;
mod sync;

pub use gmail::Gmail;
pub use oauth::{OAuthClient, Tokens, GMAIL_READONLY, SIGN_IN_SCOPES, SIGN_IN_WAIT};
pub use sync::{fetch, reference, save, Conversation, Message, Need, RECENT, SERVICE, STARRED};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Google sign-in: {0}")]
    SignIn(String),
    #[error("Google no longer lets TimeBox read this mailbox. Sign in with Google again.")]
    SignedOut,
    #[error("Gmail: {0}")]
    Mail(String),
    /// The sign-in worked but the app could not keep it.
    #[error("{0}")]
    Save(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
