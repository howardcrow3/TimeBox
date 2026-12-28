use chrono::{Duration, Local, NaiveDateTime, TimeZone};
use chrono_tz::Tz;

/// Whose clock dates are read on: this computer's, or a named place's.
#[derive(Debug, Clone, Copy, Default)]
pub enum Zone {
    #[default]
    Here,
    At(Tz),
}

impl Zone {
    /// `name` is like America/Los_Angeles.
    pub fn named(name: &str) -> Option<Self> {
        name.parse().ok().map(Self::At)
    }

    pub fn clock(self, ms: i64) -> Option<NaiveDateTime> {
        match self {
            Self::Here => Local
                .timestamp_millis_opt(ms)
                .single()
                .map(|t| t.naive_local()),
            Self::At(z) => z.timestamp_millis_opt(ms).single().map(|t| t.naive_local()),
        }
    }

    /// A time that a clock change skips that day moves one hour on.
    pub fn at(self, clock: NaiveDateTime) -> Option<i64> {
        let ms = |t: NaiveDateTime| match self {
            Self::Here => Local
                .from_local_datetime(&t)
                .earliest()
                .map(|t| t.timestamp_millis()),
            Self::At(z) => z
                .from_local_datetime(&t)
                .earliest()
                .map(|t| t.timestamp_millis()),
        };
        ms(clock).or_else(|| ms(clock + Duration::hours(1)))
    }
}
