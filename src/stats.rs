//! When time was spent, on a person's own clock: by day, month and hour of the week. The stats
//! pages' shared part, for whatever was watched, read or heard.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::backup::dates::days_from_civil;
use crate::follow::date;

const DAY: i64 = 86_400;
/// Clock changes a clock takes: two a year for a lifetime.
const MOST_CHANGES: usize = 200;

/// A person's clock: how far from UTC, in minutes, from when on (Unix seconds). A year has more
/// than one where clocks go forward and back, and an hour off would put evenings in the wrong
/// hour for half of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock(Vec<(i64, i64)>);

impl Clock {
    /// `offset` minutes from UTC, then each of `changes` as `time:offset`, comma-separated and
    /// in order of time. None when that's not what they say.
    pub fn parse(offset: i64, changes: Option<&str>) -> Option<Clock> {
        let mut all = vec![(i64::MIN, offset)];
        for change in changes.into_iter().flat_map(|c| c.split(',')) {
            let (time, offset) = change.split_once(':')?;
            all.push((time.parse().ok()?, offset.parse().ok()?));
        }
        let ordered = all.windows(2).all(|pair| pair[0].0 < pair[1].0);
        let real = all.iter().all(|(_, o)| (-840..=840).contains(o));
        (ordered && real && all.len() <= MOST_CHANGES + 1).then_some(Clock(all))
    }

    /// `at_ms` (milliseconds since the epoch) as seconds on this clock.
    fn local(&self, at_ms: i64) -> i64 {
        let at = at_ms.div_euclid(1000);
        let after = self.0.partition_point(|(from, _)| *from <= at);
        at + 60 * self.0[after - 1].1
    }

    /// The day since 1970 `at_ms` falls on.
    pub fn day(&self, at_ms: i64) -> i64 {
        self.local(at_ms).div_euclid(DAY)
    }

    /// The year `at_ms` falls in.
    pub fn year(&self, at_ms: i64) -> i64 {
        let day = day_name(self.day(at_ms));
        day.split('-')
            .next()
            .and_then(|y| y.parse().ok())
            .unwrap_or(0)
    }

    /// When `year` begins on this clock, in milliseconds since the epoch.
    pub fn new_year(&self, year: i64) -> i64 {
        let midnight = days_from_civil(year, 1, 1) * DAY;
        // The offset that holds then is the one that puts it at midnight.
        let at = |(_, offset): &(i64, i64)| midnight - 60 * offset;
        let found = self
            .0
            .iter()
            .map(at)
            .find(|at| self.local(at * 1000) == midnight);
        found.unwrap_or_else(|| at(&self.0[0])) * 1000
    }
}

/// Time added up by when it began.
#[derive(Debug, Default)]
pub struct Times {
    total: i64,
    days: BTreeMap<i64, i64>,
    /// By day of the week, Monday first, and hour.
    week: [[i64; 24]; 7],
}

/// Minutes on one day (YYYY-MM-DD).
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Day {
    pub date: String,
    pub minutes: i64,
}

/// Minutes in one month (YYYY-MM).
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Month {
    pub month: String,
    pub minutes: i64,
}

impl Times {
    /// Adds `ms` that began at `at_ms`. All of it counts where it began, past midnight too.
    pub fn add(&mut self, clock: &Clock, at_ms: i64, ms: i64) {
        if ms <= 0 {
            return;
        }
        let local = clock.local(at_ms);
        let day = local.div_euclid(DAY);
        self.total += ms;
        *self.days.entry(day).or_default() += ms;
        // 1970-01-01 was a Thursday.
        let weekday = usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0);
        let hour = usize::try_from(local.rem_euclid(DAY) / 3600).unwrap_or(0);
        self.week[weekday][hour] += ms;
    }

    /// Adds what another kind of pastime took.
    pub fn merge(&mut self, other: &Times) {
        self.total += other.total;
        for (day, ms) in &other.days {
            *self.days.entry(*day).or_default() += ms;
        }
        for (hours, more) in self.week.iter_mut().zip(&other.week) {
            for (hour, ms) in hours.iter_mut().zip(more) {
                *hour += ms;
            }
        }
    }

    pub fn minutes(&self) -> i64 {
        minutes(self.total)
    }

    /// Minutes in each hour of the day, whichever day it was.
    pub fn hours(&self) -> [i64; 24] {
        std::array::from_fn(|hour| minutes(self.week.iter().map(|day| day[hour]).sum()))
    }

    /// Each day with any time, oldest first.
    pub fn days(&self) -> Vec<Day> {
        self.days
            .iter()
            .map(|(day, ms)| Day {
                date: day_name(*day),
                minutes: minutes(*ms),
            })
            .collect()
    }

    /// Each month with any time, oldest first.
    pub fn months(&self) -> Vec<Month> {
        let mut months = BTreeMap::<String, i64>::new();
        for (day, ms) in &self.days {
            let mut month = day_name(*day);
            month.truncate(month.len() - 3);
            *months.entry(month).or_default() += ms;
        }
        months
            .into_iter()
            .map(|(month, ms)| Month {
                month,
                minutes: minutes(ms),
            })
            .collect()
    }

    /// The day with the most time, the latest of a tie.
    pub fn busiest(&self) -> Option<Day> {
        let (day, ms) = self.days.iter().max_by_key(|(day, ms)| (**ms, **day))?;
        Some(Day {
            date: day_name(*day),
            minutes: minutes(*ms),
        })
    }

    /// Minutes in each hour of the week, Monday first.
    pub fn week(&self) -> [[i64; 24]; 7] {
        self.week.map(|day| day.map(minutes))
    }
}

/// A day since 1970 as YYYY-MM-DD.
pub fn day_name(day: i64) -> String {
    date(day * DAY)
}

/// Whole minutes, rounded down.
pub fn minutes(ms: i64) -> i64 {
    ms / 60_000
}

/// Time added up by name, for genres, people and the like.
#[derive(Debug, Default)]
pub struct Named(BTreeMap<String, i64>);

/// Minutes with one name.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Share {
    pub name: String,
    pub minutes: i64,
}

impl Named {
    pub fn add(&mut self, name: &str, ms: i64) {
        if ms > 0 {
            *self.0.entry(name.to_owned()).or_default() += ms;
        }
    }

    /// The `most` with the most time, most first, by name in a tie.
    pub fn top(self, most: usize) -> Vec<Share> {
        let mut all: Vec<(String, i64)> = self.0.into_iter().collect();
        all.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));
        all.truncate(most);
        all.into_iter()
            .map(|(name, ms)| Share {
                name,
                minutes: minutes(ms),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
