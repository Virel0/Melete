//! Wanting a comic's chapters before a volume collects them, when an admin asked for a series'
//! from one on. A chapter a library has, or one inside what a volume here collects, isn't
//! wanted: which chapters a volume collects is read from its own pages' names and folders
//! ("Blue Lock v03 c020 - p004", "Chapter 20/004"), never guessed from its number. A chapter's
//! number is written "c20" wherever a volume's might stand beside it.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::SqlitePool;

use crate::books::naming::{self, Number};

/// Fewest pages of a chapter that make a volume hold it: fewer is a preview of the next one.
const FEWEST_PAGES: i64 = 5;
/// Most chapters one release is read as holding: more is two numbers that aren't a range.
const MOST_IN_ONE: f64 = 500.0;

/// The chapters wanted of a comic.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapters {
    /// From this one on.
    pub from: f64,
    /// Those a comics library has.
    pub have: Vec<f64>,
    /// The first and last chapter each volume in a comics library collects.
    pub collected: Vec<(f64, f64)>,
    /// The last one release names have shown, once one has.
    pub seen: Option<i64>,
}

impl Chapters {
    /// Whether chapter `number` is wanted: asked for, not here, and in no volume that is.
    pub fn wants(&self, number: f64) -> bool {
        number >= self.from
            && !self.have.contains(&number)
            && !self
                .collected
                .iter()
                .any(|(first, last)| (*first..=*last).contains(&number))
    }

    /// Whether one that has come out is wanted; while none has been seen, yes, so it's looked
    /// for.
    pub fn missing(&self) -> bool {
        self.seen.is_none_or(|seen| {
            let first = (self.from.ceil() as i64).max(1);
            (first..=seen).any(|n| self.wants(n as f64))
        })
    }

    /// The wanted chapters from `first` to `last`, written "c20".
    pub(super) fn within(&self, first: &Number, last: &Number) -> Vec<String> {
        if first.value == last.value {
            let one = self.wants(first.value).then(|| format!("c{}", first.text));
            return one.into_iter().collect();
        }
        if last.value - first.value > MOST_IN_ONE {
            return Vec::new();
        }
        (first.value.ceil() as i64..=last.value.floor() as i64)
            .filter(|n| self.wants(*n as f64))
            .map(|n| format!("c{n}"))
            .collect()
    }
}

/// A chapter one volume in a comics library holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Collected {
    /// The volume's edition, and its library.
    pub edition_id: i64,
    pub library_id: i64,
    pub number: f64,
    pub pages: i64,
}

/// The one chapter a volume's page is of, by its name or else the folder it's in.
fn chapter_of_page(name: &str) -> Option<f64> {
    let parts: Vec<&str> = name.split('/').collect();
    let last = parts.len().saturating_sub(1);
    parts.iter().enumerate().rev().find_map(|(at, part)| {
        let named = naming::comic(part, at != last);
        named
            .number
            .filter(|_| named.chapter)
            .map(|number| number.value)
    })
}

/// Every chapter the volumes of the series with `key` in comics libraries hold, as their pages
/// say; a few pages of one are a preview and don't count. Nor do those of volumes that number
/// their chapters from the start again, which aren't the series' own numbers.
pub async fn collected(pool: &SqlitePool, key: &str) -> anyhow::Result<Vec<Collected>> {
    let rows: Vec<(i64, i64, String, i64, Option<f64>)> = sqlx::query_as(
        "SELECT e.id, e.library_id, min(g.name), count(*), k.series_order FROM book_series s
         JOIN book_works k ON k.series_id = s.id AND NOT k.chapter
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
             AND e.read_error IS NULL AND e.drm = 0
         JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
         JOIN book_pages g ON g.edition_id = e.id AND g.chapter IS NOT NULL
         WHERE s.key = ? GROUP BY e.id, g.chapter ORDER BY e.id",
    )
    .bind(key)
    .fetch_all(pool)
    .await?;
    let mut pages: BTreeMap<(i64, i64, String), (f64, i64)> = BTreeMap::new();
    let mut orders: BTreeMap<i64, f64> = BTreeMap::new();
    for (edition, library, name, count, order) in rows {
        orders.extend(order.map(|order| (edition, order)));
        if let Some(number) = chapter_of_page(&name) {
            let held = pages
                .entry((edition, library, number.to_string()))
                .or_insert((number, 0));
            held.1 += count;
        }
    }
    let mut found: Vec<Collected> = pages
        .into_iter()
        .filter(|(_, (_, pages))| *pages >= FEWEST_PAGES)
        .map(|((edition_id, library_id, _), (number, pages))| Collected {
            edition_id,
            library_id,
            number,
            pages,
        })
        .collect();
    found.sort_by(|a, b| {
        (a.edition_id.cmp(&b.edition_id)).then_with(|| a.number.total_cmp(&b.number))
    });
    let again = numbered_again(&found, &orders);
    found.retain(|c| !again.contains(&c.edition_id));
    Ok(found)
}

/// The volumes whose chapter numbers aren't the series': a later volume that starts no further on
/// than an earlier one numbers its chapters from the start again, and then the earlier one's
/// can't be told from it either. Two editions of one volume say the same and both stay. A volume
/// without a number of its own can't be placed among the others, so its chapters don't count.
fn numbered_again(held: &[Collected], orders: &BTreeMap<i64, f64>) -> BTreeSet<i64> {
    let starts: Vec<(i64, f64, f64)> = held
        .chunk_by(|a, b| a.edition_id == b.edition_id)
        .filter_map(|volume| {
            let first = volume.first()?;
            Some((
                first.edition_id,
                *orders.get(&first.edition_id)?,
                first.number,
            ))
        })
        .collect();
    let mut again: BTreeSet<i64> = (held.iter().map(|c| c.edition_id))
        .filter(|edition| !orders.contains_key(edition))
        .collect();
    for (early, order, from) in &starts {
        for (late, later, start) in &starts {
            if later > order && start <= from {
                again.extend([*early, *late]);
            }
        }
    }
    // With no other volume to compare: only the first holds the series' first chapter.
    again.extend(
        (starts.iter())
            .filter(|(_, order, start)| *order > 1.0 && *start <= 1.0)
            .map(|(edition, ..)| *edition),
    );
    again
}

/// The first and last chapter of each volume among `held`.
fn ranges(held: &[Collected]) -> Vec<(f64, f64)> {
    held.chunk_by(|a, b| a.edition_id == b.edition_id)
        .filter_map(|volume| Some((volume.first()?.number, volume.last()?.number)))
        .collect()
}

/// The chapters wanted of the series with `key` from `from` on, with what comics libraries have.
pub(super) async fn chapters_of(
    pool: &SqlitePool,
    key: &str,
    from: f64,
    seen: Option<i64>,
) -> anyhow::Result<Chapters> {
    let have: Vec<f64> = sqlx::query_scalar(
        "SELECT DISTINCT k.series_order FROM book_series s
         JOIN book_works k ON k.series_id = s.id AND k.chapter
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
         JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
         WHERE s.key = ?",
    )
    .bind(key)
    .fetch_all(pool)
    .await?;
    Ok(Chapters {
        from,
        have,
        collected: ranges(&collected(pool, key).await?),
        seen,
    })
}

#[cfg(test)]
mod tests;
