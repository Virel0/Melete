//! What the automatic mode did, listed for the Make room page, and undoing one action: a title
//! moved to the trash is put back, file by file, never over anything; a swap or compression is
//! called off while it's still waiting its turn. One already under way or done can't be called
//! off here: its old copy goes to the trash once it's replaced, where Replaced files can put it
//! back. A removal whose files were still moving to the trash is put back from Replaced files.
//! Undone, a wanted title that was monitored before is monitored again.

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
    /// A removal whose files were still moving to the trash: put back from Replaced files.
    pub moving: bool,
}

/// What the automatic mode did in the last 30 days, the latest first.
///
/// # Errors
///
/// When the database can't be read.
pub async fn acted(pool: &SqlitePool) -> sqlx::Result<Vec<Acted>> {
    sqlx::query_as(
        "SELECT id, library_id, kind, title_id, title, action, saves, acted_at, undone_at, moving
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
    let found: Option<Logged> = sqlx::query_as(
        "SELECT action, kind, title_id, acted_at, undone_at, moving, monitored
         FROM make_room_auto_actions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(logged) = found else {
        return Ok(Err(NotUndone::NotFound));
    };
    if logged.undone_at.is_some() {
        return Ok(Err(NotUndone::AlreadyUndone));
    }
    if logged.moving {
        return Ok(Err(NotUndone::Failed(
            "its files were still moving to the trash; once there, Replaced files puts them back"
                .into(),
        )));
    }
    let undone = match logged.action.as_str() {
        "delete" => put_back(pool, id).await?,
        _ => call_off(pool, &logged).await?,
    };
    if let Ok(done) = &undone {
        let (wanted, column) = if logged.kind == "series" {
            ("wanted_series", "series_id")
        } else {
            ("wanted_movies", "movie_id")
        };
        let mut tx = crate::db::write(pool).await?;
        sqlx::query("UPDATE make_room_auto_actions SET undone_at = ? WHERE id = ?")
            .bind(unix_now())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if logged.monitored == Some(true) {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {wanted} SET monitored = 1 WHERE {column} = ?"
            )))
            .bind(logged.title_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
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

/// An action as undoing reads it.
#[derive(sqlx::FromRow)]
struct Logged {
    action: String,
    kind: String,
    title_id: i64,
    acted_at: i64,
    undone_at: Option<i64>,
    moving: bool,
    monitored: Option<bool>,
}

/// Calls off the swaps or compressions an action started that are still waiting their turn; any
/// it started that's under way or done is said so. Those an admin started before are left be.
/// A swap being searched for is waited for, so its grab can't follow a call-off.
async fn call_off(pool: &SqlitePool, logged: &Logged) -> anyhow::Result<Result<Undone, NotUndone>> {
    let swap = logged.action == "swap";
    let _not_while_searching = if swap {
        Some(crate::make_room::swapping::SEARCHING.lock().await)
    } else {
        None
    };
    let (table, waiting, started) = if swap {
        ("swaps", "'waiting'", "'grabbed', 'done'")
    } else {
        ("compressions", "'waiting'", "'running', 'done'")
    };
    let column = if logged.kind == "series" {
        "series_id"
    } else {
        "movie_id"
    };
    let of_title =
        format!("started_at >= ?2 AND file_id IN (SELECT id FROM media_files WHERE {column} = ?1)");
    let mut tx = crate::db::write(pool).await?;
    let called_off = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE state = {waiting} AND {of_title}"
    )))
    .bind(logged.title_id)
    .bind(logged.acted_at)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let under_way: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE state IN ({started}) AND {of_title}"
    )))
    .bind(logged.title_id)
    .bind(logged.acted_at)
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
