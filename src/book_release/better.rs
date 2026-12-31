//! Upgrades of books and comics, off until an admin turns them on: a wanted ebook Melete
//! downloaded in a format ranked below another is looked for in a better one, and a manga
//! volume wanted in colour that was taken in black and white is looked for in colour. A book
//! or volume that came any other way is never looked for again. What a better one replaces is
//! dealt with once it's in the library ([`crate::upgrades::trash_bettered`]).

use std::borrow::Cow;

use sqlx::SqlitePool;

use super::{Rules, Wanted, parse};
use crate::books::naming::Number;
use crate::languages::Language;

/// What a wanted book or comic the library has may still be taken for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Better {
    /// The place in the ranking a format has to be above; None when the book isn't looked for in
    /// a better one.
    pub above: Option<i64>,
    /// The volumes here in black and white that a coloured release may bring.
    pub volumes: Vec<f64>,
    /// The language of the copies here, which a better one has to be in when none was asked
    /// for.
    pub language: Option<String>,
}

/// The language a copy is in, by what its file says and what its release's name says: English
/// when neither says any, as names that say none nearly always are; None when they differ.
pub(crate) fn language_of(file: Option<&str>, release: &str) -> Option<String> {
    let file = file.and_then(Language::parse).map(|l| l.base);
    let named = parse(release).language.map(str::to_owned);
    match (file, named) {
        (Some(file), Some(named)) if file != named => None,
        (file, named) => Some(file.or(named).unwrap_or_else(|| "en".to_owned())),
    }
}

/// The one language of copies, each with what its file says and its release's name; None when
/// they aren't all in one.
fn one_language<'a>(
    mut copies: impl Iterator<Item = (Option<&'a str>, &'a str)>,
) -> Option<String> {
    let (file, release) = copies.next()?;
    let first = language_of(file, release)?;
    copies
        .all(|(file, release)| language_of(file, release).as_ref() == Some(&first))
        .then_some(first)
}

/// SQL: the name of the release a done download for the wanted item `w` placed edition `e` of
/// library `l` from, while the file is still as it was placed; NULL when none did, or when an
/// admin had it brought home unchecked. `column` is the download's for the item, and `also`
/// asks more of the download; both are code, never input.
fn placed_from(column: &str, also: &str) -> String {
    format!(
        "(SELECT d.title FROM placed_files p JOIN downloads d ON d.id = p.download_id
              AND d.{column} = w.id AND d.state = 'imported' AND d.import_anyway = 0 {also}
          WHERE p.path = rtrim(l.path, '/') || '/' || e.rel_path AND p.size = e.size
            AND p.modified_ns / 1000000000 = e.modified_at LIMIT 1)"
    )
}

impl Better {
    /// Whether anything better is looked for.
    pub fn wanted(&self) -> bool {
        self.above.is_some() || !self.volumes.is_empty()
    }
}

impl Wanted {
    /// What's wanted of a release that is, or isn't, `coloured`: a coloured one may also bring
    /// the volumes here in black and white.
    pub(crate) fn of_release(&self, coloured: bool) -> Cow<'_, Wanted> {
        if !coloured || self.better.volumes.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut wanted = self.clone();
        wanted.have.retain(|v| !self.better.volumes.contains(v));
        wanted.language = wanted.language.or_else(|| self.better.language.clone());
        Cow::Owned(wanted)
    }
}

/// Whether books and comics are upgraded.
pub async fn upgrades(pool: &SqlitePool) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM book_upgrades WHERE enabled = 1)")
        .fetch_one(pool)
        .await
}

/// Turns upgrades on or off.
pub async fn set_upgrades(pool: &SqlitePool, on: bool, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO book_upgrades (id, enabled, updated_at) VALUES (1, ?, ?)
         ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled,
             updated_at = excluded.updated_at",
    )
    .bind(on)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// A copy of a wanted book that's here.
#[derive(sqlx::FromRow)]
struct Here {
    library_id: i64,
    rel_path: String,
    format: String,
    language: Option<String>,
    /// The release it came from; None when Melete didn't bring it, or it changed since.
    release: Option<String>,
}

/// What wanted ebook `id` may still be taken for: a format above the best one's that is here or
/// that a download has brought before, in the language it's here in. Nothing unless upgrades
/// are on, the book is here, a download for it placed every copy of it, and the ranking has a
/// better format. What `download` itself placed doesn't count, as it's then asking for itself.
pub(super) async fn better_book(
    pool: &SqlitePool,
    id: i64,
    download: Option<i64>,
    rules: &Rules,
) -> sqlx::Result<Better> {
    let none = Better::default();
    if !upgrades(pool).await? {
        return Ok(none);
    }
    let here: Vec<Here> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.library_id, e.rel_path, e.format, e.language, {} AS release
         FROM wanted_books w
         JOIN book_works k ON k.key = w.key OR k.id IN (SELECT i.work_id FROM book_editions i
             JOIN wanted_book_isbns b ON b.isbn = i.isbn WHERE b.wanted_book_id = w.id)
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
         JOIN libraries l ON l.id = e.library_id AND l.kind = 'books'
         WHERE w.id = ?1 AND w.kind = 'book'
           AND NOT EXISTS (SELECT 1 FROM placed_files p WHERE p.download_id = ?2
               AND p.path = rtrim(l.path, '/') || '/' || e.rel_path)",
        placed_from("wanted_book_id", "")
    )))
    .bind(id)
    .bind(download)
    .fetch_all(pool)
    .await?;
    if here.is_empty() || here.iter().any(|copy| copy.release.is_none()) {
        return Ok(none);
    }
    let copies = here
        .iter()
        .filter_map(|c| Some((c.language.as_deref(), c.release.as_deref()?)));
    let Some(language) = one_language(copies) else {
        return Ok(none);
    };
    // A copy brought before counts even when it isn't here now, so it isn't fetched over and
    // over.
    let brought: Vec<String> = sqlx::query_scalar(
        "SELECT p.path FROM placed_files p JOIN downloads d ON d.id = p.download_id
         WHERE d.wanted_book_id = ?1 AND d.state = 'imported' AND d.id IS NOT ?2",
    )
    .bind(id)
    .bind(download)
    .fetch_all(pool)
    .await?;
    let extensions = brought
        .iter()
        .filter_map(|p| p.rsplit_once('.').map(|(_, extension)| extension));
    let best = here
        .iter()
        .map(|copy| copy.format.as_str())
        .chain(extensions)
        .map(|format| rules.place("book", format))
        .max()
        .unwrap_or_default();
    let formats = &rules.books[..rules.books.len() - best as usize];
    if formats.is_empty() || (download.is_none() && in_the_way(pool, &here, formats).await?) {
        return Ok(none);
    }
    Ok(Better {
        above: Some(best),
        language: Some(language),
        ..none
    })
}

/// Whether a file here, of another work by what it says, has the name a better copy in one of
/// `formats` would get beside `here`: it would be fetched only to find no room.
async fn in_the_way(pool: &SqlitePool, here: &[Here], formats: &[String]) -> sqlx::Result<bool> {
    for copy in here {
        let stem = copy.rel_path.rsplit_once('.').map_or("", |(stem, _)| stem);
        for format in formats {
            let taken: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM book_editions
                     WHERE library_id = ? AND rel_path = ? AND missing_since IS NULL)",
            )
            .bind(copy.library_id)
            .bind(format!("{stem}.{}", format.to_lowercase()))
            .fetch_one(pool)
            .await?;
            if taken {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The formats download `download` for wanted book `id` may bring home, best first: the
/// ranking's for its `kind`, only the better ones when the book is here and being upgraded. One
/// from the Internet Archive brings only the format its result named: beside a scan's PDF is an
/// EPUB made of it by machine.
pub async fn formats_taken(
    pool: &SqlitePool,
    id: i64,
    download: i64,
    kind: &str,
) -> anyhow::Result<Vec<String>> {
    let rules = super::rules(pool).await?;
    let mut formats = rules.ranking(kind).to_vec();
    let better = better_book(pool, id, Some(download), &rules).await?;
    if let Some(above) = better.above {
        formats.truncate(formats.len() - usize::try_from(above)?);
    }
    let named: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(d.decision, '$.format') FROM downloads d
         JOIN indexers i ON i.id = d.indexer_id AND i.kind = 'archive'
         WHERE d.id = ?",
    )
    .bind(download)
    .fetch_optional(pool)
    .await?
    .flatten();
    if let Some(named) = named {
        formats.retain(|f| *f == named);
    }
    Ok(formats)
}

/// The volumes of wanted comic `id` a coloured release may bring though they're here, with the
/// language they're in: it's wanted in colour, and each copy of them was placed by a download
/// for it that was taken only because black and white is allowed. One a coloured download has
/// brought before is left.
pub(super) async fn better_comic(pool: &SqlitePool, id: i64) -> sqlx::Result<Better> {
    let mut better = Better::default();
    if !upgrades(pool).await? {
        return Ok(better);
    }
    let here: Vec<(f64, Option<String>, Option<String>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT k.series_order, e.language, {}
             FROM wanted_comics w
             JOIN book_series s ON s.key = w.key
             JOIN book_works k ON k.series_id = s.id AND k.series_order IS NOT NULL
                 AND NOT k.chapter
             JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
             JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
             WHERE w.id = ?1 AND w.colour = 'colour'
               AND k.series_order NOT IN (SELECT CAST(j.value AS REAL)
                   FROM downloads d, json_each(d.decision, '$.volumes') j
                   WHERE d.wanted_comic_id = ?1 AND d.state = 'imported'
                     AND json_extract(d.decision, '$.coloured') = 1)
             ORDER BY k.series_order, e.id",
            placed_from(
                "wanted_comic_id",
                "AND json_extract(d.decision, '$.fallback') = 1"
            )
        )))
        .bind(id)
        .fetch_all(pool)
        .await?;
    for copies in here.chunk_by(|(a, ..), (b, ..)| a == b) {
        if copies.iter().any(|(_, _, release)| release.is_none()) {
            continue;
        }
        let said = copies
            .iter()
            .filter_map(|(_, file, release)| Some((file.as_deref(), release.as_deref()?)));
        let Some(language) = one_language(said) else {
            continue;
        };
        // One search looks for one language: the first volume's.
        if *better.language.get_or_insert_with(|| language.clone()) == language {
            better.volumes.push(copies[0].0);
        }
    }
    Ok(better)
}

/// Leaves only the volumes `wanted` still asks for among those it may take in colour.
pub(super) fn only_wanted(wanted: &mut Wanted) {
    let asked: Vec<f64> = {
        let coloured = wanted.of_release(true);
        let volumes = wanted.better.volumes.iter().copied();
        volumes
            .filter(|&value| {
                let text = value.to_string();
                let at = Number { text, value };
                !super::wanted_volumes(&coloured, &at, &at).is_empty()
            })
            .collect()
    };
    wanted.better.volumes = asked;
}

#[cfg(test)]
mod tests;
