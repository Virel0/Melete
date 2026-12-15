//! What came of each admin's ask for an episode's styled subtitles (`styled_subtitle_asks`):
//! waiting, kept, refused or failed, and why.

use sqlx::SqlitePool;

use super::Outcome;
use crate::db::unix_now;

/// Notes that an admin asked for `files`' styled subtitles. Those already waiting stay as they
/// are; the ones newly waiting are returned, to be looked for.
///
/// # Errors
///
/// When the database can't be written.
pub async fn ask(pool: &SqlitePool, files: &[i64]) -> sqlx::Result<Vec<i64>> {
    let mut newly = Vec::new();
    for &file_id in files {
        let asked = sqlx::query(
            "INSERT INTO styled_subtitle_asks (file_id, state, reason, asked_at, done_at)
             VALUES (?1, 'waiting', NULL, ?2, NULL)
             ON CONFLICT (file_id) DO UPDATE SET state = 'waiting', reason = NULL,
                 asked_at = excluded.asked_at, done_at = NULL
             WHERE state <> 'waiting' OR asked_at < ?3",
        )
        .bind(file_id)
        .bind(unix_now())
        .bind(*super::STARTED)
        .execute(pool)
        .await?;
        if asked.rows_affected() > 0 {
            newly.push(file_id);
        }
    }
    Ok(newly)
}

/// Notes what came of an ask.
///
/// # Errors
///
/// When the database can't be written.
pub async fn answer(pool: &SqlitePool, file_id: i64, outcome: &Outcome) -> sqlx::Result<()> {
    let (state, reason) = match outcome {
        Outcome::Kept => ("kept", None),
        Outcome::Refused(why) => ("refused", Some(why.as_str())),
        Outcome::Failed(why) => ("failed", Some(why.as_str())),
    };
    sqlx::query(
        "UPDATE styled_subtitle_asks SET state = ?, reason = ?, done_at = ? WHERE file_id = ?",
    )
    .bind(state)
    .bind(reason)
    .bind(unix_now())
    .bind(file_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// The last ask for an episode, as shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub file_id: i64,
    pub season: i64,
    pub episode: i64,
    /// "waiting", "kept", "refused" or "failed"; one left waiting when Melete stopped is
    /// "failed".
    pub state: String,
    pub reason: Option<String>,
    pub asked_at: i64,
}

/// The last ask for each of a series' episodes present, by season and episode.
///
/// # Errors
///
/// When the database can't be read.
pub async fn asks_for_series(pool: &SqlitePool, series_id: i64) -> sqlx::Result<Vec<Asked>> {
    let rows: Vec<(i64, i64, i64, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT a.file_id, f.season, f.episode, a.state, a.reason, a.asked_at
         FROM styled_subtitle_asks a JOIN media_files f ON f.id = a.file_id
         WHERE f.series_id = ? AND f.missing_since IS NULL ORDER BY f.season, f.episode, f.id",
    )
    .bind(series_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(file_id, season, episode, state, reason, asked_at)| {
            let stopped = state == "waiting" && asked_at < *super::STARTED;
            Asked {
                file_id,
                season,
                episode,
                state: if stopped { "failed".to_owned() } else { state },
                reason: if stopped {
                    Some("Melete stopped before it was done; ask again".to_owned())
                } else {
                    reason
                },
                asked_at,
            }
        })
        .collect())
}
