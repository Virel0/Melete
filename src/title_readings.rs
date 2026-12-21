//! Music titles and names in another script shown with their reading in Latin letters and
//! their English, and found by either: track titles and artists, album titles and artists, and
//! artists' names.
//!
//! Readings are worked out on the server with the lyrics' romanisation ([`crate::romanise`]),
//! off unless `MELETE_TITLE_READINGS=on`: in the background after each scan, and for every row
//! once it's turned on. Chinese characters are read as Japanese when the text, or the text
//! beside it, has kana: a track's title, artist, album and album artist; an album's title,
//! artist and tracks; an artist's name, their albums and those albums' tracks, and the tracks
//! crediting them. Nothing leaves the server for them.
//!
//! English comes from the household's LibreTranslate, off unless `MELETE_TITLE_TRANSLATION=on`
//! with LibreTranslate set up ([`translating`]). Only text in a script other than Latin is sent.
//!
//! Both are stored on the rows, with a key folding them for search (`reading_key`), and are
//! worked out afresh when the text changes (the database's triggers clear them). Turned off,
//! what's stored is cleared, so the API shows none.

use std::sync::Arc;

use sqlx::{Row, SqlitePool};
use tokio::task::JoinHandle;

use crate::{jobs, libretranslate, romanise};

pub mod translating;

/// Rows worked out per transaction, so a first fill doesn't hold the database long.
const BATCH: i64 = 500;

/// Text with a Chinese character in it (SQLite's GLOB compares code points): one read as having
/// nothing to read may be read once kana come beside it.
const KANJI: &str = "*[㐀-䶿一-鿿豈-﫿々]*";

/// Words of a Japanese reading left in lower case inside a title: particles and the like.
const PARTICLES: &[&str] = &[
    "no", "wa", "ga", "ni", "o", "e", "to", "de", "mo", "ka", "ya", "yo", "ne", "kara", "made",
];

/// One text column of a table, with the columns holding its reading and its English.
pub(crate) struct Field {
    pub(crate) text: &'static str,
    pub(crate) reading: &'static str,
    pub(crate) english: &'static str,
}

/// A table with text to read, the text beside each row its Chinese characters are read with
/// (an SQL expression over the row as `x`), and whether a row read as having nothing is read
/// again (when that text beside it can grow without the row changing).
pub(crate) struct Table {
    pub(crate) name: &'static str,
    pub(crate) fields: &'static [Field],
    context: &'static str,
    again: bool,
}

pub(crate) const TABLES: &[Table] = &[
    Table {
        name: "music_tracks",
        fields: &[
            Field {
                text: "title",
                reading: "title_reading",
                english: "title_english",
            },
            Field {
                text: "artist",
                reading: "artist_reading",
                english: "artist_english",
            },
        ],
        context: "(SELECT a.title || ' ' || a.artist_name FROM music_albums a
            WHERE a.id = x.album_id)",
        again: false,
    },
    Table {
        name: "music_albums",
        fields: &[
            Field {
                text: "title",
                reading: "title_reading",
                english: "title_english",
            },
            Field {
                text: "artist_name",
                reading: "artist_reading",
                english: "artist_english",
            },
        ],
        context: "(SELECT group_concat(t.title || ' ' || coalesce(t.artist, ''), ' ')
            FROM music_tracks t WHERE t.album_id = x.id)",
        again: true,
    },
    Table {
        name: "music_artists",
        fields: &[Field {
            text: "name",
            reading: "name_reading",
            english: "name_english",
        }],
        context: "coalesce((SELECT group_concat(a.title, ' ') FROM music_albums a
                WHERE a.artist_id = x.id), '') || ' ' ||
            coalesce((SELECT group_concat(t.title, ' ') FROM music_tracks t
                JOIN music_albums a ON a.id = t.album_id WHERE a.artist_id = x.id), '') || ' ' ||
            coalesce((SELECT group_concat(t.title, ' ') FROM music_track_artists ta
                JOIN music_tracks t ON t.id = ta.track_id WHERE ta.artist_id = x.id), '')",
        again: true,
    },
];

/// Whether text has a letter of a script other than Latin: what's sent to be translated.
pub fn non_latin(text: &str) -> bool {
    text.chars().any(|c| c.is_alphabetic() && !latin(c))
}

fn latin(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c,
            'ª' | 'º' | '\u{00C0}'..='\u{02AF}' | '\u{1D00}'..='\u{1DBF}' | '\u{1E00}'..='\u{1EFF}'
            | '\u{2C60}'..='\u{2C7F}' | '\u{A720}'..='\u{A7FF}' | '\u{AB30}'..='\u{AB6F}'
            | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}')
}

/// The reading of `text` in Latin letters, as a title: each word capitalised but particles,
/// words written in Latin letters already as they are. Empty when there's nothing to read.
pub fn reading(text: Option<&str>, japanese: bool) -> String {
    let Some(text) = text else {
        return String::new();
    };
    let Some(read) = romanise::line(text, japanese) else {
        return String::new();
    };
    let written: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_lowercase)
        .collect();
    let words: Vec<String> = read
        .split(' ')
        .enumerate()
        .map(|(i, word)| {
            let bare: String = word
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase();
            let small = japanese && i > 0 && PARTICLES.contains(&bare.as_str());
            match word.chars().next() {
                Some(first) if first.is_ascii_lowercase() && !small && !written.contains(&bare) => {
                    first.to_ascii_uppercase().to_string() + &word[1..]
                }
                _ => word.to_owned(),
            }
        })
        .collect();
    words.join(" ")
}

/// Works out the readings not yet worked out (new rows, changed text), and those of rows read as
/// having nothing whose text beside them may have kana now; then the search keys. How many rows
/// got readings.
///
/// # Errors
///
/// Fails when the database can't be read or written.
pub async fn fill(pool: &SqlitePool) -> sqlx::Result<u64> {
    let mut filled = 0;
    for table in TABLES {
        filled += fill_table(pool, table).await?;
    }
    rekey(pool).await?;
    Ok(filled)
}

async fn fill_table(pool: &SqlitePool, table: &Table) -> sqlx::Result<u64> {
    let Table {
        name,
        fields,
        context,
        again,
    } = table;
    let texts: Vec<String> = fields.iter().map(|f| format!("x.{}", f.text)).collect();
    let readings: Vec<String> = fields.iter().map(|f| format!("x.{}", f.reading)).collect();
    let mut wanted = format!("x.{} IS NULL", fields[0].reading);
    if *again {
        for f in *fields {
            wanted += &format!(" OR (x.{} = '' AND x.{} GLOB ?3)", f.reading, f.text);
        }
    }
    let select = format!(
        "SELECT x.id, {}, {}, {context} FROM {name} x
         WHERE ({wanted}) AND x.id > ?1 ORDER BY x.id LIMIT ?2",
        texts.join(", "),
        readings.join(", ")
    );
    // Written only if the text is still the one read: changed meanwhile, it was cleared again.
    let sets: Vec<String> = fields
        .iter()
        .map(|f| format!("{} = ?", f.reading))
        .collect();
    let guards: Vec<String> = fields.iter().map(|f| format!("{} IS ?", f.text)).collect();
    let update = format!(
        "UPDATE {name} SET {}, reading_key = NULL WHERE id = ? AND {}",
        sets.join(", "),
        guards.join(" AND ")
    );
    let n = fields.len();
    let mut filled = 0;
    let mut after = i64::MIN;
    loop {
        let mut query = sqlx::query(sqlx::AssertSqlSafe(select.as_str()))
            .bind(after)
            .bind(BATCH);
        if *again {
            query = query.bind(KANJI);
        }
        let rows = query.fetch_all(pool).await?;
        let Some(last) = rows.last() else { break };
        after = last.try_get(0)?;
        let mut tx = crate::db::write(pool).await?;
        for row in &rows {
            let text: Vec<Option<String>> =
                (1..=n).map(|i| row.try_get(i)).collect::<Result<_, _>>()?;
            let old: Vec<Option<String>> = (n + 1..=2 * n)
                .map(|i| row.try_get(i))
                .collect::<Result<_, _>>()?;
            let beside: Option<String> = row.try_get(2 * n + 1)?;
            let japanese = text
                .iter()
                .chain(std::iter::once(&beside))
                .flatten()
                .any(|t| romanise::japanese(t));
            let new: Vec<String> = text
                .iter()
                .map(|t| reading(t.as_deref(), japanese))
                .collect();
            if new.iter().map(Some).eq(old.iter().map(Option::as_ref)) {
                continue;
            }
            let mut query = sqlx::query(sqlx::AssertSqlSafe(update.as_str()));
            for reading in &new {
                query = query.bind(reading);
            }
            query = query.bind(row.try_get::<i64, _>(0)?);
            for t in &text {
                query = query.bind(t);
            }
            filled += query.execute(&mut *tx).await?.rows_affected();
        }
        tx.commit().await?;
        if (rows.len() as i64) < BATCH {
            break;
        }
    }
    Ok(filled)
}

/// Clears every reading, as turning them off means, then works out the search keys again. How
/// many rows had readings.
///
/// # Errors
///
/// Fails when the database can't be written.
pub async fn forget(pool: &SqlitePool) -> sqlx::Result<u64> {
    clear(pool, |f| f.reading).await
}

/// Clears one kind of column (readings or English) in every table, then the search keys.
pub(crate) async fn clear(
    pool: &SqlitePool,
    column: fn(&Field) -> &'static str,
) -> sqlx::Result<u64> {
    let mut cleared = 0;
    for table in TABLES {
        let sets: Vec<String> = table
            .fields
            .iter()
            .map(|f| format!("{} = NULL", column(f)))
            .collect();
        let any: Vec<String> = table
            .fields
            .iter()
            .map(|f| format!("{} IS NOT NULL", column(f)))
            .collect();
        let sql = format!(
            "UPDATE {} SET {}, reading_key = NULL WHERE {}",
            table.name,
            sets.join(", "),
            any.join(" OR ")
        );
        cleared += sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(pool)
            .await?
            .rows_affected();
    }
    rekey(pool).await?;
    Ok(cleared)
}

/// Works out the search key of every row whose readings or English changed: both folded as
/// searches fold their words, so "aonosumika" and "ao no sumika" find 青のすみか.
///
/// # Errors
///
/// Fails when the database can't be read or written.
pub async fn rekey(pool: &SqlitePool) -> sqlx::Result<u64> {
    let mut keyed = 0;
    for table in TABLES {
        let columns: Vec<&str> = table
            .fields
            .iter()
            .map(|f| f.reading)
            .chain(table.fields.iter().map(|f| f.english))
            .collect();
        let select = format!(
            "SELECT id, {} FROM {} WHERE reading_key IS NULL AND id > ? ORDER BY id LIMIT ?",
            columns.join(", "),
            table.name
        );
        let guards: Vec<String> = columns.iter().map(|c| format!("{c} IS ?")).collect();
        let update = format!(
            "UPDATE {} SET reading_key = ? WHERE id = ? AND {}",
            table.name,
            guards.join(" AND ")
        );
        let mut after = i64::MIN;
        loop {
            let rows = sqlx::query(sqlx::AssertSqlSafe(select.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(pool)
                .await?;
            let Some(last) = rows.last() else { break };
            after = last.try_get(0)?;
            let mut tx = crate::db::write(pool).await?;
            for row in &rows {
                let values: Vec<Option<String>> = (1..=columns.len())
                    .map(|i| row.try_get(i))
                    .collect::<Result<_, _>>()?;
                let parts: Vec<Option<&str>> = values.iter().map(Option::as_deref).collect();
                let mut query = sqlx::query(sqlx::AssertSqlSafe(update.as_str()))
                    .bind(crate::search_keys::search_key(&parts))
                    .bind(row.try_get::<i64, _>(0)?);
                for value in &values {
                    query = query.bind(value);
                }
                keyed += query.execute(&mut *tx).await?.rows_affected();
            }
            tx.commit().await?;
            if (rows.len() as i64) < BATCH {
                break;
            }
        }
    }
    Ok(keyed)
}

/// Works out readings now, then after each scan and every few hours, while they're on.
pub async fn run(pool: SqlitePool) {
    jobs::repeat_task(
        "title-readings",
        jobs::EVERY,
        &jobs::TITLE_READINGS,
        || async {
            match fill(&pool).await {
                Ok(0) => {}
                Ok(filled) => tracing::info!(filled, "worked out music titles' readings"),
                Err(err) => tracing::error!(
                    error = format!("{err:#}"),
                    "working out music titles' readings stopped"
                ),
            }
        },
    )
    .await;
}

/// [`forget`], logged: run while readings are off, at startup and whenever the settings are
/// saved.
pub async fn forget_while_off(pool: SqlitePool) {
    match forget(&pool).await {
        Ok(0) => {}
        Ok(forgotten) => tracing::info!(forgotten, "title readings are off; cleared them"),
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't clear music titles' readings"
        ),
    }
}

/// How readings and English are set up: readings on or off, and LibreTranslate when
/// translating titles is on and it's set up.
pub struct Setup {
    readings: bool,
    translator: Option<Arc<libretranslate::Client>>,
}

impl Setup {
    /// As `config` sets them up.
    ///
    /// # Errors
    ///
    /// Fails only when LibreTranslate's HTTP client can't be built.
    pub fn of(config: &crate::config::Config) -> anyhow::Result<Setup> {
        let translator = match (&config.translation, config.titles.translation) {
            (Some(t), true) => Some(Arc::new(libretranslate::Client::new(
                &t.url,
                t.api_key.clone(),
            )?)),
            _ => None,
        };
        Ok(Setup {
            readings: config.titles.readings,
            translator,
        })
    }

    /// Starts the work for each: its pass while it's on, clearing what it stored while it's
    /// off.
    pub fn spawn(&self, pool: &SqlitePool, tasks: &mut Vec<JoinHandle<()>>) {
        if self.readings {
            tasks.push(tokio::spawn(run(pool.clone())));
        } else {
            tasks.push(tokio::spawn(forget_while_off(pool.clone())));
        }
        match &self.translator {
            Some(client) => {
                tasks.push(tokio::spawn(translating::run(pool.clone(), client.clone())))
            }
            None => tasks.push(tokio::spawn(translating::forget_while_off(pool.clone()))),
        }
    }
}

#[cfg(test)]
mod tests;
