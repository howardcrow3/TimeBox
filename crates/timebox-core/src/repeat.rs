use chrono::{Datelike, Days, NaiveDate, Weekday};

use crate::{Repeat, Zone};

pub fn day_of_month(zone: Zone, due: i64) -> Option<u32> {
    zone.clock(due).map(|d| d.day())
}

/// The next time a task is due: the first one after both the last due time and now, so a task
/// finished late does not come back already overdue. The clock time stays the same.
pub fn next(zone: Zone, every: Repeat, due: i64, day: Option<u32>, now: i64) -> Option<i64> {
    let at = zone.clock(due)?;
    let mut date = at.date();
    loop {
        date = after(every, date, day.unwrap_or(at.day()))?;
        let next = zone.at(date.and_time(at.time()))?;
        if next > now {
            return Some(next);
        }
    }
}

fn after(every: Repeat, date: NaiveDate, day: u32) -> Option<NaiveDate> {
    match every {
        Repeat::Daily => date.checked_add_days(Days::new(1)),
        Repeat::Weekly => date.checked_add_days(Days::new(7)),
        Repeat::Weekdays => {
            let on = match date.weekday() {
                Weekday::Fri => 3,
                Weekday::Sat => 2,
                _ => 1,
            };
            date.checked_add_days(Days::new(on))
        }
        Repeat::Monthly => {
            let (y, m) = (
                date.year() + (date.month() / 12) as i32,
                date.month() % 12 + 1,
            );
            in_month(y, m, day)
        }
        Repeat::Yearly => in_month(date.year() + 1, date.month(), day),
    }
}

/// That day, or the month's last when it is shorter.
fn in_month(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    (28..=day.max(28))
        .rev()
        .chain([day])
        .filter(|d| *d <= day)
        .find_map(|d| NaiveDate::from_ymd_opt(year, month, d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    fn at(y: i32, m: u32, d: u32) -> i64 {
        Local
            .with_ymd_and_hms(y, m, d, 12, 0, 0)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn each_kind_of_repeat() {
        let t = at(2026, 1, 30); // a Friday
        for (every, want) in [
            (Repeat::Daily, at(2026, 1, 31)),
            (Repeat::Weekdays, at(2026, 2, 2)),
            (Repeat::Weekly, at(2026, 2, 6)),
            (Repeat::Monthly, at(2026, 2, 28)),
            (Repeat::Yearly, at(2027, 1, 30)),
        ] {
            assert_eq!(
                next(Zone::Here, every, t, Some(30), t),
                Some(want),
                "{every:?}"
            );
        }
    }

    #[test]
    fn the_31st_comes_back_after_a_short_month() {
        let feb = at(2026, 2, 28);
        assert_eq!(
            next(Zone::Here, Repeat::Monthly, feb, Some(31), feb),
            Some(at(2026, 3, 31))
        );
        assert_eq!(
            next(Zone::Here, Repeat::Monthly, at(2026, 12, 5), Some(5), 0),
            Some(at(2027, 1, 5))
        );
        assert_eq!(
            next(Zone::Here, Repeat::Yearly, at(2024, 2, 29), Some(29), 0),
            Some(at(2025, 2, 28))
        );
    }

    #[test]
    fn a_task_finished_late_is_not_overdue_again() {
        let next = next(
            Zone::Here,
            Repeat::Daily,
            at(2026, 1, 1),
            Some(1),
            at(2026, 1, 10),
        )
        .unwrap();
        assert_eq!(next, at(2026, 1, 11));
    }
}
