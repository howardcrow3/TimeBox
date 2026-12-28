//! Tasks from every service, each with its whole history. Screens and connectors both go through
//! [`Store`], and nothing here knows about a particular mail or AI service.
mod export;
mod model;
mod remind;
mod repeat;
mod store;
mod sync;
mod trial;
mod zone;

pub use model::{
    Account, Draft, Edit, Entry, Item, Kind, List, Member, NewItem, Repeat, State, Step, Who,
};
pub use remind::reminders;
pub use store::{Store, StoreError};
pub use sync::{Change, Scope, Thing};
pub use trial::{Trial, TRIAL_DAYS};
pub use zone::Zone;
