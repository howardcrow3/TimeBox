//! Which tasks to remind the person about.
use chrono::{Local, NaiveTime, TimeZone};

use crate::{Item, State};

/// When to say something about a task: when it is due, or at 8 in the morning of that day when it
/// has no time, and when it comes back from being snoozed. Nothing is said while it is snoozed.
fn times(i: &Item) -> impl Iterator<Item = i64> {
    let due = i.due.and_then(|due| {
        if !i.all_day {
            return Some(due);
        }
        let day = Local.timestamp_millis_opt(due).single()?.date_naive();
        let eight = day.and_time(NaiveTime::from_hms_opt(8, 0, 0)?);
        Some(
            Local
                .from_local_datetime(&eight)
                .earliest()?
                .timestamp_millis(),
        )
    });
    let back = i.snooze_until;
    due.filter(move |d| back.is_none_or(|b| *d > b))
        .into_iter()
        .chain(back)
}

/// The open tasks whose moment came after `since` and not later than `now`.
pub fn reminders(items: &[Item], since: i64, now: i64) -> Vec<&Item> {
    items
        .iter()
        .filter(|i| i.state == State::Open && times(i).any(|t| t > since && t <= now))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, NewItem, Store};

    fn at(day: u32, hour: u32) -> i64 {
        Local
            .with_ymd_and_hms(2027, 3, day, hour, 0, 0)
            .unwrap()
            .timestamp_millis()
    }
    fn task(due: Option<i64>, all_day: bool, snooze: Option<i64>) -> Vec<Item> {
        let s = Store::in_memory().unwrap();
        let i = s.put(&NewItem::own("Call")).unwrap();
        s.edit(
            &i.id,
            &Edit {
                title: i.title,
                priority: 3,
                due,
                all_day,
                repeat: None,
                list: None,
            },
        )
        .unwrap();
        s.snooze(&i.id, snooze).unwrap();
        s.items().unwrap()
    }

    #[test]
    fn a_task_with_a_time_is_said_once_then() {
        let i = task(Some(at(3, 15)), false, None);
        assert!(reminders(&i, at(3, 13), at(3, 14)).is_empty());
        assert_eq!(reminders(&i, at(3, 14), at(3, 15)).len(), 1);
        assert!(reminders(&i, at(3, 15), at(3, 16)).is_empty());
    }

    #[test]
    fn a_task_for_a_whole_day_is_said_that_morning() {
        let i = task(Some(at(4, 0) - 1), true, None);
        assert!(reminders(&i, at(3, 0), at(3, 7)).is_empty());
        assert_eq!(reminders(&i, at(3, 7), at(3, 8)).len(), 1);
        assert!(reminders(&i, at(3, 8), at(4, 9)).is_empty());
    }

    #[test]
    fn a_snoozed_task_waits_until_it_comes_back() {
        let i = task(Some(at(3, 15)), false, Some(at(5, 8)));
        assert!(reminders(&i, at(3, 0), at(4, 0)).is_empty());
        assert_eq!(reminders(&i, at(4, 0), at(5, 8)).len(), 1);
    }

    #[test]
    fn a_finished_task_says_nothing() {
        let mut i = task(Some(at(3, 15)), false, None);
        i[0].state = State::Done;
        assert!(reminders(&i, at(3, 0), at(4, 0)).is_empty());
    }
}
