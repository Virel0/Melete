//! The cards of a year, in the order they're told, and what each needs to be worth showing.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde_json::Map;

use super::super::rankings::titles;
use super::*;
use crate::rankings::{Kind, ranked};
use crate::stats::minutes;

/// Less than this in the whole year is no story.
const ENOUGH_MINUTES: i64 = 60;
/// Titles needed for a guess and for a top list.
const ENOUGH_TITLES: usize = 3;
const TOP: usize = 5;
/// Days with anything before the hours of the day, or the busiest one, say something.
const ENOUGH_DAYS: usize = 7;
const ENOUGH_MONTHS: usize = 3;
/// What makes a day or a sitting a surprise: episodes of one series, and minutes at a book.
const MANY_EPISODES: i64 = 4;
const LONG_SITTING: i64 = 60;
/// Ranked titles shown.
const HIGHEST: usize = 3;

/// One pastime in the year, with what's needed to compare it.
struct Part {
    pastime: Pastime,
    this: Tally,
    last: Tally,
    /// Kept from before the year began, and from before the last one did.
    whole: bool,
    comparable: bool,
    first_at: i64,
    /// Your liked titles of its list, best first.
    liked: Vec<Title>,
}

/// What the music cards need: what was played most, and the listening age.
#[derive(Default)]
pub(super) struct Played {
    pub(super) songs: Vec<Value>,
    pub(super) artists: Vec<Value>,
    pub(super) age: Option<Value>,
}

/// What a year held, ready to be told.
pub(super) struct Year<'a> {
    clock: &'a Clock,
    /// Those with any time, most first.
    parts: Vec<Part>,
    times: Times,
    /// What this person may see now; anything else counts but isn't named.
    known: HashMap<Title, Value>,
}

impl<'a> Year<'a> {
    /// `from` and `before`: when the year and the one before it began.
    pub(super) async fn load(
        state: &ReplayState,
        current: &CurrentUser,
        clock: &'a Clock,
        (from, before): (i64, i64),
        pasts: Vec<(Pastime, Past)>,
    ) -> sqlx::Result<Year<'a>> {
        // When each history began: the first thing in it, whichever pastime it was.
        let began: Vec<(Pastime, i64)> = pasts
            .iter()
            .filter_map(|(pastime, past)| Some((*pastime, past.first_at?)))
            .collect();
        let mut parts = Vec::new();
        for (pastime, past) in pasts {
            let kept = began.iter().filter(|(p, _)| p.kept_with(pastime));
            let Some(first_at) = kept.map(|(_, at)| *at).min() else {
                continue;
            };
            let [this, last] = past.tallies;
            if this.times.minutes() == 0 {
                continue;
            }
            let rankings = ranked(&state.pool, current.user.id, pastime.list()).await?;
            let liked = rankings.iter().filter(|r| r.feeling == Feeling::Liked);
            parts.push(Part {
                pastime,
                this,
                last,
                whole: first_at < from,
                comparable: first_at < before,
                first_at,
                liked: liked.map(Ranking::title).collect(),
            });
        }
        parts.sort_by_key(|p| Reverse(p.this.times.minutes()));
        let mut times = Times::default();
        for part in &parts {
            times.merge(&part.this.times);
        }
        let all: Vec<Title> = parts
            .iter()
            .flat_map(|p| &p.this.spent)
            .map(|s| s.title)
            .collect();
        let known = titles::known(&state.pool, &current.access, state.archive, &all).await?;
        Ok(Year {
            clock,
            parts,
            times,
            known,
        })
    }

    /// Each card's figures under its name, null for one that's left out, and `cards`, the names
    /// of the rest in order.
    pub(super) fn cards(&self, year: i64, played: Played) -> Map<String, Value> {
        let top = self.top();
        let music = (played.artists.len() >= ENOUGH_TITLES)
            .then(|| json!({ "top_artists": played.artists, "top_songs": played.songs }));
        let told = [
            ("total", Some(self.total())),
            ("guess", self.guess(&top)),
            ("top", top.first().map(|s| self.item(s))),
            (
                "top_five",
                (top.len() >= ENOUGH_TITLES).then(|| self.items(&top[..top.len().min(TOP)])),
            ),
            ("music", music),
            ("listening_age", played.age),
            ("months", self.months(year)),
            ("hours", self.hours()),
            ("surprise", self.surprise()),
            ("last_year", self.last_year()),
            ("ranked", self.ranked()),
            ("summary", Some(self.summary())),
        ];
        let enough = self.times.minutes() >= ENOUGH_MINUTES;
        let mut names = Vec::new();
        let mut cards = Map::new();
        for (name, card) in told {
            let card = card.filter(|_| enough);
            if card.is_some() {
                names.push(name);
            }
            cards.insert(name.into(), json!(card));
        }
        cards.insert("cards".into(), json!(names));
        cards
    }

    /// Every title with time that may be named, most first, the latest of a tie.
    fn top(&self) -> Vec<&Spent> {
        let mut all: Vec<&Spent> = self.parts.iter().flat_map(|p| self.of(p)).collect();
        sort(&mut all);
        all
    }

    /// A part's titles that may be named.
    fn of<'p>(&'p self, part: &'p Part) -> impl Iterator<Item = &'p Spent> {
        part.this
            .spent
            .iter()
            .filter(|s| s.ms > 0 && self.known.contains_key(&s.title))
    }

    fn item(&self, spent: &Spent) -> Value {
        json!({
            "title": self.known.get(&spent.title),
            "minutes": minutes(spent.ms),
            "finished": spent.finished,
            "last_on": day_name(self.clock.day(spent.last_at)),
        })
    }

    fn items(&self, spent: &[&Spent]) -> Value {
        spent.iter().map(|s| self.item(s)).collect()
    }

    fn total(&self) -> Value {
        let parts = self.parts.iter().map(|p| {
            json!({
                "pastime": p.pastime,
                "minutes": p.this.times.minutes(),
                "finished": p.this.finished,
                "since": (!p.whole).then(|| day_name(self.clock.day(p.first_at))),
            })
        });
        json!({
            "minutes": self.times.minutes(),
            "days": self.times.days().len(),
            "parts": parts.collect::<Vec<_>>(),
        })
    }

    /// Three titles to pick the top one from, by name so that the order gives nothing away.
    /// Only when one of them clearly took the most.
    fn guess(&self, top: &[&Spent]) -> Option<Value> {
        let choices = top.get(..ENOUGH_TITLES)?;
        if minutes(choices[0].ms) == minutes(choices[1].ms) {
            return None;
        }
        let mut titles: Vec<&Value> = choices
            .iter()
            .filter_map(|s| self.known.get(&s.title))
            .collect();
        titles.sort_by_key(|t| t["title"].as_str().map(str::to_lowercase));
        Some(json!({ "titles": titles }))
    }

    fn months(&self, year: i64) -> Option<Value> {
        let had = self.times.months();
        if had.len() < ENOUGH_MONTHS {
            return None;
        }
        let minutes: Vec<i64> = (1..=12)
            .map(|month| {
                let name = format!("{year}-{month:02}");
                had.iter()
                    .find(|m| m.month == name)
                    .map_or(0, |m| m.minutes)
            })
            .collect();
        let fullest = most(&minutes) + 1;
        Some(json!({ "minutes": minutes, "fullest": fullest }))
    }

    fn hours(&self) -> Option<Value> {
        let hours = self.times.hours();
        (self.times.days().len() >= ENOUGH_DAYS)
            .then(|| json!({ "minutes": hours, "fullest": most(&hours) }))
    }

    /// The most episodes of one series in a day, else the longest sitting with a book, else a
    /// day that held twice what others did.
    fn surprise(&self) -> Option<Value> {
        let best = |books: bool, least: i64| {
            let parts = self.parts.iter();
            parts
                .filter(|p| (p.pastime == Pastime::Books) == books)
                .flat_map(|p| &p.this.records)
                .filter(|r| r.amount >= least && self.known.contains_key(&r.title))
                .max_by_key(|r| (r.amount, r.day))
        };
        let told = |what: &str, record: &Record| {
            json!({
                "what": what,
                "date": day_name(record.day),
                "amount": record.amount,
                "title": self.known.get(&record.title),
            })
        };
        if let Some(run) = best(false, MANY_EPISODES) {
            return Some(told("episodes_in_a_day", run));
        }
        if let Some(sitting) = best(true, LONG_SITTING) {
            return Some(told("long_sitting", sitting));
        }
        let days = self.times.days().len();
        let busiest = self.times.busiest()?;
        (days >= ENOUGH_DAYS && busiest.minutes * days as i64 >= 2 * self.times.minutes()).then(
            || {
                json!({
                    "what": "busiest_day",
                    "date": busiest.date,
                    "amount": busiest.minutes,
                    "title": null,
                })
            },
        )
    }

    /// Against the year before, for what was already kept when that one began; the biggest
    /// change first.
    fn last_year(&self) -> Option<Value> {
        let mut parts: Vec<(Pastime, i64, i64)> = self
            .parts
            .iter()
            .filter(|p| p.comparable)
            .map(|p| {
                let (this, last) = (p.this.times.minutes(), p.last.times.minutes());
                (p.pastime, this, last)
            })
            .collect();
        parts.sort_by_key(|(_, this, last)| Reverse((this - last).abs()));
        (!parts.is_empty()).then(|| {
            let parts = parts.iter().map(|(pastime, this, last)| {
                json!({ "pastime": pastime, "minutes": this, "last_minutes": last })
            });
            json!({ "parts": parts.collect::<Vec<_>>() })
        })
    }

    /// The year's titles you put highest: each list's best, then each one's second.
    fn ranked(&self) -> Option<Value> {
        let lists: Vec<Vec<Title>> = self
            .parts
            .iter()
            .map(|p| {
                let mut liked = p.liked.clone();
                liked.retain(|t| self.of(p).any(|s| s.title == *t));
                liked
            })
            .collect();
        let titles: Vec<&Value> = (0..HIGHEST)
            .flat_map(|nth| lists.iter().filter_map(move |list| list.get(nth)))
            .filter_map(|title| self.known.get(title))
            .take(HIGHEST)
            .collect();
        (!titles.is_empty()).then(|| json!({ "titles": titles }))
    }

    /// Each pastime's top title, for the last card.
    fn summary(&self) -> Value {
        let best = self.parts.iter().map(|part| {
            let mut titles: Vec<&Spent> = self.of(part).collect();
            sort(&mut titles);
            json!({
                "pastime": part.pastime,
                "minutes": part.this.times.minutes(),
                "top": titles.first().map(|s| self.item(s)),
            })
        });
        json!({
            "minutes": self.times.minutes(),
            "days": self.times.days().len(),
            "parts": best.collect::<Vec<_>>(),
        })
    }
}

/// Most time first, then the latest, then by id.
fn sort(titles: &mut [&Spent]) {
    let kind = |k: Kind| k.column();
    titles.sort_by_key(|s| (Reverse((s.ms, s.last_at)), kind(s.title.0), s.title.1));
}

/// Where the most is, the first of a tie.
fn most(minutes: &[i64]) -> usize {
    let at = minutes
        .iter()
        .enumerate()
        .max_by_key(|(i, m)| (**m, Reverse(*i)));
    at.map_or(0, |(i, _)| i)
}
