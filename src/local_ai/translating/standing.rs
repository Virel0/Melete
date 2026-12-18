//! How translations stand, for the apps: a file's translations for its version now, and those
//! a person asked for that aren't settled, or settled since a time, for the event stream. Who
//! asked is kept beside each translation (`machine_translation_asks`) and goes with it.

use serde::Serialize;
use sqlx::SqlitePool;

use super::Version;
use crate::access::Access;
use crate::local_ai::subtitles::track_id;

/// A translation as the apps see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Translation {
    /// The file it's for.
    pub file: i64,
    /// Its id in the file's subtitle list, once it's made.
    pub track: Option<String>,
    /// The subtitle it's translated from, by its id in the list.
    pub from_track: String,
    /// The language it's in.
    pub language: String,
    /// The language it's translated from.
    pub from_language: String,
    /// `waiting`, `made` or `failed`.
    pub state: String,
    /// Why the last try failed, when it did.
    pub error: Option<String>,
    /// Lines translated so far, once the background task has started on it.
    pub lines_done: Option<i64>,
    /// The subtitle's lines, once the background task has started on it.
    pub lines_total: Option<i64>,
}

type Row = (
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<i64>,
);

impl Translation {
    fn of(row: Row) -> Self {
        let (file, language, from_track, from_language, state, error, done, total) = row;
        Translation {
            file,
            track: (state == "made").then(|| track_id(&format!("translated:{language}"))),
            from_track,
            language,
            from_language,
            state,
            error,
            lines_done: done,
            lines_total: total,
        }
    }
}

/// The columns a [`Row`] is read from, of `machine_translations` as `t`.
const COLUMNS: &str = "t.file_id, t.language, t.source_track, t.source_language, t.state, t.error,
     t.lines_done, t.lines_total";

/// Notes that `user` asked for the translation of `version` into `language`, which must have
/// been asked for.
///
/// # Errors
///
/// When the database can't be written.
pub async fn follow(
    pool: &SqlitePool,
    user: i64,
    version: Version,
    language: &str,
) -> sqlx::Result<()> {
    let (id, size, modified) = version;
    sqlx::query(
        "INSERT INTO machine_translation_asks
             (user_id, file_id, size, modified_at, language, asked_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, file_id, size, modified_at, language)
             DO UPDATE SET asked_at = excluded.asked_at",
    )
    .bind(user)
    .bind(id)
    .bind(size)
    .bind(modified)
    .bind(language)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}

/// Notes how far the translation of `version` into `language` has got: `(done, total)` lines.
///
/// # Errors
///
/// When the database can't be written.
pub async fn progress(
    pool: &SqlitePool,
    version: Version,
    language: &str,
    (done, total): (usize, usize),
) -> sqlx::Result<()> {
    let (id, size, modified) = version;
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    sqlx::query(
        "UPDATE machine_translations SET lines_done = ?, lines_total = ?
          WHERE file_id = ? AND size = ? AND modified_at = ? AND language = ?
            AND state = 'waiting'",
    )
    .bind(count(done))
    .bind(count(total))
    .bind(id)
    .bind(size)
    .bind(modified)
    .bind(language)
    .execute(pool)
    .await?;
    Ok(())
}

/// The translations of `version` of a file, by language.
///
/// # Errors
///
/// When the database can't be read.
pub async fn of_file(pool: &SqlitePool, version: Version) -> sqlx::Result<Vec<Translation>> {
    let (id, size, modified) = version;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM machine_translations t
          WHERE t.file_id = ? AND t.size = ? AND t.modified_at = ? ORDER BY t.language"
    )))
    .bind(id)
    .bind(size)
    .bind(modified)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Translation::of).collect())
}

/// The translations `user` asked for, of files `access` lets them see as they are now, that are
/// waiting or were settled at `since` or after, oldest asked first.
///
/// # Errors
///
/// When the database can't be read.
pub async fn followed(
    pool: &SqlitePool,
    user: i64,
    access: &Access,
    since: i64,
) -> sqlx::Result<Vec<Translation>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM machine_translation_asks a
           JOIN machine_translations t ON t.file_id = a.file_id AND t.size = a.size
                AND t.modified_at = a.modified_at AND t.language = a.language
           JOIN media_files f ON f.id = t.file_id AND f.size = t.size
                AND f.modified_at = t.modified_at AND f.missing_since IS NULL
          WHERE a.user_id = ? AND (t.state = 'waiting' OR t.made_at >= ?) AND {}
          ORDER BY a.asked_at, t.file_id, t.language",
        access.file_sql("f")
    )))
    .bind(user)
    .bind(since)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Translation::of).collect())
}

#[cfg(test)]
mod tests;
