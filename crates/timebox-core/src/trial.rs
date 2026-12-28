//! The free trial. There is no price yet, so there is nothing to unlock it with. What the person can
//! no longer do once it is over is decided in one place, [`Store::may_change`].
use serde::Serialize;

use crate::store::now;
use crate::{Store, StoreError};

pub const TRIAL_DAYS: i64 = 14;
const DAY: i64 = 86_400_000;
const START: &str = "trial:start";
/// The newest time TimeBox has seen, so setting the clock back does not give more days.
const SEEN: &str = "trial:seen";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub start: i64,
    /// Rounded up: with an hour to go it is still 1.
    pub days_left: i64,
    pub ended: bool,
}

impl Trial {
    fn at(start: i64, now: i64) -> Self {
        let left = start + TRIAL_DAYS * DAY - now;
        Self {
            start,
            days_left: ((left + DAY - 1) / DAY).clamp(0, TRIAL_DAYS),
            ended: left <= 0,
        }
    }
}

impl Store {
    /// Where the trial stands. The first call starts it. `elsewhere` is the start kept outside the
    /// database, and the earlier of the two counts, so losing one does not start it again.
    pub fn trial(&self, elsewhere: Option<i64>) -> Result<Trial, StoreError> {
        self.trial_at(now(), elsewhere)
    }

    fn trial_at(&self, now: i64, elsewhere: Option<i64>) -> Result<Trial, StoreError> {
        let (known, seen) = (self.time(START)?, self.time(SEEN)?);
        let now = seen.map_or(now, |s| s.max(now));
        let start = known.into_iter().chain(elsewhere).min().unwrap_or(now);
        if known != Some(start) {
            self.set_setting(START, &start.to_string())?;
        }
        // Asked all the time, so not written every time.
        if seen.is_none_or(|s| now - s > DAY / 24) {
            self.set_setting(SEEN, &now.to_string())?;
        }
        Ok(Trial::at(start, now))
    }

    fn time(&self, name: &str) -> Result<Option<i64>, StoreError> {
        Ok(self.setting(name)?.and_then(|t| t.parse().ok()))
    }

    /// After the trial TimeBox is view only: everything can be looked at and exported, and nothing
    /// changed here. What the person's other devices send still arrives. An AI app's connector
    /// never starts the trial, only the app does.
    pub fn may_change(&self) -> Result<(), StoreError> {
        let Some(start) = self.time(START)? else {
            return Ok(());
        };
        let now = self.time(SEEN)?.map_or(now(), |s| s.max(now()));
        if Trial::at(start, now).ended {
            return Err(StoreError::TrialEnded);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, NewItem};

    const T: i64 = 1_800_000_000_000;

    #[test]
    fn it_counts_down_and_ends_after_exactly_14_days() {
        let s = Store::in_memory().unwrap();
        let left = |at| s.trial_at(at, None).unwrap();
        assert_eq!(left(T).days_left, 14);
        assert_eq!(left(T + 1).days_left, 14);
        assert_eq!(left(T + DAY).days_left, 13);
        let last = left(T + 14 * DAY - 1);
        assert_eq!((last.days_left, last.ended), (1, false));
        let over = left(T + 14 * DAY);
        assert_eq!((over.days_left, over.ended), (0, true));
    }

    #[test]
    fn a_new_database_or_an_older_clock_gives_no_more_days() {
        let s = Store::in_memory().unwrap();
        assert!(s.trial_at(T + 20 * DAY, Some(T)).unwrap().ended);
        assert_eq!(s.trial_at(T + 20 * DAY, None).unwrap().start, T);
        assert!(s.trial_at(T + DAY, None).unwrap().ended);
    }

    #[test]
    fn after_it_everything_can_be_seen_and_nothing_changed() {
        let s = Store::in_memory().unwrap();
        // The app has not been opened yet.
        let id = s.put(&NewItem::own("Milk")).unwrap().id;
        s.trial(None).unwrap();
        s.add_step(&id, "Find a bag").unwrap();
        let step = s.item(&id).unwrap().steps[0].id.clone();
        let list = s.add_list("Home").unwrap().id;
        let before = s.item(&id).unwrap();
        s.trial(Some(now() - 14 * DAY)).unwrap();
        let edit = Edit {
            title: "Oat milk".into(),
            priority: 1,
            due: None,
            all_day: false,
            repeat: None,
            list: None,
        };
        let tried = [
            s.put(&NewItem::own("Eggs")).map(drop),
            s.reply(&id, "Two litres"),
            s.finish(&id),
            s.reopen(&id),
            s.edit(&id, &edit),
            s.delete(&id),
            s.add_step(&id, "Pay"),
            s.check_step(&step, true),
            s.delete_step(&step),
            s.share(&id, true),
            s.snooze(&id, Some(1)),
            s.set_draft(&id, None),
            s.ask(&id, "claude", "Claude", "Which?", &[]),
            s.add_list("Work").map(drop),
            s.delete_list(&list),
        ];
        for t in tried {
            assert!(matches!(t, Err(StoreError::TrialEnded)));
        }
        assert_eq!(s.items().unwrap(), [before]);
        assert!(s.history(&id).unwrap().is_empty());
        assert_eq!(s.lists().unwrap().len(), 1);
        assert!(s.export().unwrap().contains("Milk"));
    }
}
