//! Tasks from every service, each with its whole history. Screens and connectors both go through
//! [`Store`], and nothing here knows about a particular mail or AI service.
mod model;
mod repeat;
mod store;

pub use model::{Account, Draft, Edit, Entry, Item, Kind, List, NewItem, Repeat, State, Step, Who};
pub use store::{Store, StoreError};
