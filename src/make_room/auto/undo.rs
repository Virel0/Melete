//! What the automatic mode did, listed for the Make room page, and undoing one action: a title
//! moved to the trash is put back, file by file, never over anything; a swap or compression is
//! called off while it's still waiting its turn. One already under way or done can't be called
//! off here: its old copy goes to the trash once it's replaced, where Replaced files can put it
//! back.

use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::unix_now;
use crate::upgrades::NotRestored;

/// How long actions stay listed: as long as what they moved stays in the trash.
const LISTED_FOR: i64 = crate::upgrades::KEEP_SECONDS;

/// One action the automatic mode took, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Acted {
    /// Its id, for undoing it.
    pub id: i64,
    /// The library the title is in.
    pub library_id: i64,
    /// `movie` or `series`.
    pub kind: String,
    /// The library movie's or series' id.
    pub title_id: i64,
    /// The title and its year, as it was listed.
    pub title: String,
    /// `delete`, `swap` or `compress`.
    pub action: String,
    /// The space it was expected to free, in bytes.
    pub saves: i64,
    /// When, in Unix seconds.
    pub acted_at: i64,
    /// When it was undone; None while it stands.
    pub undone_at: Option<i64>,
}

/// What the automatic mode did in the last 30 days, the latest first.
///
/// # Errors
///
/// When the database can't be read.
pub async fn acted(pool: &SqlitePool) -> sqlx::Result<Vec<Acted>> {
    sqlx::query_as(
        "SELECT id, library_id, kind, title_id, title, action, saves, acted_at, undone_at
         FROM make_room_auto_actions WHERE acted_at >= ? ORDER BY acted_at DESC, id DESC",
    )
    .bind(unix_now() - LISTED_FOR)
    .fetch_all(pool)
    .await
}

/// Why an action wasn't undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotUndone {
    NotFound,
    AlreadyUndone,
    /// Some or all of it couldn't be undone; the reason. What could be was.
    Failed(String),
}

/// What undoing did: files put back from the trash, and swaps or compressions called off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Undone {
    pub restored: usize,
    pub called_off: u64,
}

/// Undoes one action.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn undo(pool: &SqlitePool, id: i64) -> anyhow::Result<Result<Undone, NotUndone>> {
    let found: Option<(String, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT action, kind, title_id, undone_at FROM make_room_auto_actions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((action, kind, title_id, undone_at)) = found else {
        return Ok(Err(NotUndone::NotFound));
    };
    if undone_at.is_some() {
        return Ok(Err(NotUndone::AlreadyUndone));
    }
    let undone = match action.as_str() {
        "delete" => put_back(pool, id).await?,
        _ => call_off(pool, &action, &kind, title_id).await?,
    };
    if let Ok(done) = &undone {
        sqlx::query("UPDATE make_room_auto_actions SET undone_at = ? WHERE id = ?")
            .bind(unix_now())
            .bind(id)
            .execute(pool)
            .await?;
        tracing::info!(
            id,
            restored = done.restored,
            called_off = done.called_off,
            "an automatic make room action was undone"
        );
    }
    Ok(undone)
}

/// Puts back every file a delete moved to the trash; one put back already counts as back.
async fn put_back(pool: &SqlitePool, id: i64) -> anyhow::Result<Result<Undone, NotUndone>> {
    let entries: Vec<i64> = sqlx::query_scalar(
        "SELECT trashed_file_id FROM make_room_auto_trash WHERE action_id = ?
         ORDER BY trashed_file_id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let mut undone = Undone::default();
    let mut failed = Vec::new();
    for entry in entries {
        match crate::upgrades::restore(pool, entry).await? {
            Ok(()) => undone.restored += 1,
            Err(NotRestored::NotInTrash) => {
                let gone: bool = sqlx::query_scalar(
                    "SELECT deleted_at IS NOT NULL FROM trashed_files WHERE id = ?",
                )
                .bind(entry)
                .fetch_optional(pool)
                .await?
                .unwrap_or(true);
                if gone {
                    failed.push("a file was already deleted from the trash".to_owned());
                }
            }
            Err(NotRestored::Failed(why) | NotRestored::Waiting(why)) => failed.push(why),
        }
    }
    Ok(if failed.is_empty() {
        Ok(undone)
    } else {
        Err(NotUndone::Failed(failed.join("; ")))
    })
}

/// Calls off a title's swaps or compressions still waiting their turn; any already under way or
/// done is said so.
async fn call_off(
    pool: &SqlitePool,
    action: &str,
    kind: &str,
    title_id: i64,
) -> anyhow::Result<Result<Undone, NotUndone>> {
    let (table, waiting, started) = if action == "swap" {
        ("swaps", "'waiting'", "'grabbed', 'done'")
    } else {
        ("compressions", "'waiting'", "'running', 'done'")
    };
    let column = if kind == "series" {
        "series_id"
    } else {
        "movie_id"
    };
    let of_title = format!("file_id IN (SELECT id FROM media_files WHERE {column} = ?1)");
    let mut tx = crate::db::write(pool).await?;
    let called_off = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE state = {waiting} AND {of_title}"
    )))
    .bind(title_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let under_way: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE state IN ({started}) AND {of_title}"
    )))
    .bind(title_id)
    .fetch_one(&mut *tx)
    .await?;
    if under_way > 0 {
        // Nothing is called off unless all of it can be.
        tx.rollback().await?;
        return Ok(Err(NotUndone::Failed(format!(
            "it's already under way or done for {under_way} {}; once a copy is replaced, Replaced files can put the old one back",
            if under_way == 1 { "file" } else { "files" }
        ))));
    }
    tx.commit().await?;
    Ok(Ok(Undone {
        restored: 0,
        called_off,
    }))
}
