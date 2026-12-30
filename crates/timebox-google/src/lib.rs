//! Sign in with Google and Gmail, carried over from CeeVee's `ceevee-google`.
//!
//! Signing in asks only for `gmail.readonly`, which Google restricts: until Google has verified the
//! app, only listed test users can sign in, and each sign-in lasts a week. `gmail.send` is asked for
//! the first time the person sends a reply.
mod gmail;
mod oauth;
mod reply;
mod sync;

pub use gmail::Gmail;
pub use oauth::{
    pkce, query_param, random_token, round_trip, OAuthClient, Tokens, GMAIL_READONLY, GMAIL_SEND,
    SIGNED_IN_PAGE, SIGN_IN_SCOPES, SIGN_IN_WAIT,
};
pub use reply::{Letter, Person};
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
