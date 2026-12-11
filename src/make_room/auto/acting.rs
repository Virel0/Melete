//! Acting on one title, as an admin's action on the Make room page would, and logging it with
//! what undoing it needs: the trash entries a removal made, and whether the title was monitored.

use super::*;
use crate::upgrades::NotRemoved;

/// How acting on a title went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Done and logged; the space it's expected to free.
    Done(i64),
    /// Its files are still moving to the trash on a slow share; logged, and nothing more should
    /// be done until the next look.
    Moving,
    /// Not done: left for an admin, and said in the server's log.
    Skipped,
}

/// Whether the automatic mode acted on the title in the last 30 days, undone or not: what an
/// admin undid stays undone.
pub(super) async fn acted_lately(pool: &SqlitePool, s: &Suggestion) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM make_room_auto_actions
             WHERE kind = ? AND title_id = ? AND acted_at >= ?)",
    )
    .bind(s.kind)
    .bind(s.id)
    .bind(unix_now() - crate::upgrades::KEEP_SECONDS)
    .fetch_one(pool)
    .await
}

/// Whether a compression of the title's files failed, or a swap failed or found nothing.
pub(super) async fn tried(pool: &SqlitePool, s: &Suggestion) -> sqlx::Result<Tried> {
    let column = if s.kind == "series" {
        "series_id"
    } else {
        "movie_id"
    };
    let (compress_failed, swap_failed): (bool, bool) =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM compressions c JOIN media_files f ON f.id = c.file_id
                 WHERE f.{column} = ?1 AND c.state = 'failed'),
             EXISTS (SELECT 1 FROM swaps w JOIN media_files f ON f.id = w.file_id
                 WHERE f.{column} = ?1 AND w.state IN ('failed', 'none_found'))"
        )))
        .bind(s.id)
        .fetch_one(pool)
        .await?;
    Ok(Tried {
        compress_failed,
        swap_failed,
    })
}

/// Whether a wanted title is monitored now; None when it isn't on the wanted list.
async fn monitored(pool: &SqlitePool, s: &Suggestion) -> sqlx::Result<Option<bool>> {
    let (wanted, column) = if s.kind == "series" {
        ("wanted_series", "series_id")
    } else {
        ("wanted_movies", "movie_id")
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT max(monitored) = 1 FROM {wanted} WHERE {column} = ? HAVING count(*) > 0"
    )))
    .bind(s.id)
    .fetch_optional(pool)
    .await
}

/// What removing a title came to: its size and trash entries, still moving, or not done.
pub(super) fn removal(
    removed: Result<crate::upgrades::Removed, NotRemoved>,
) -> Result<(i64, Vec<i64>, bool), String> {
    match removed {
        Ok(removed) => Ok((removed.size, removed.trashed, false)),
        Err(NotRemoved::StillMoving(_)) => Ok((0, Vec::new(), true)),
        Err(why) => Err(format!("{why:?}")),
    }
}

/// Acts on one title and logs it, adding it to `done` before the log is written, so it's
/// alerted even if that fails.
pub(super) async fn act(
    pool: &SqlitePool,
    s: &Suggestion,
    choice: Choice,
    library: String,
    done: &mut Vec<Done>,
) -> anyhow::Result<Outcome> {
    let series = s.kind == "series";
    // Before acting, so what the action starts is from then on.
    let at = unix_now();
    let was_monitored = monitored(pool, s).await?;
    let (saves, trashed, moving) = match choice.action {
        Action::Compress => match super::super::compressing::start(pool, series, s.id).await? {
            Ok(_) => (choice.saves, Vec::new(), false),
            Err(why) => return skipped(s, format!("{why:?}")),
        },
        Action::Swap => match super::super::swapping::start(pool, series, s.id).await? {
            Ok(_) => (choice.saves, Vec::new(), false),
            Err(why) => return skipped(s, format!("{why:?}")),
        },
        Action::Delete => {
            match removal(crate::upgrades::remove_title(pool, series, s.id).await?) {
                // Still moving: what it frees is the title's size as listed.
                Ok((_, trashed, true)) => (s.size, trashed, true),
                Ok(done) => done,
                Err(why) => return skipped(s, why),
            }
        }
    };
    let title = match s.year {
        Some(year) => format!("{} ({year})", s.title),
        None => s.title.clone(),
    };
    done.push(Done {
        id: 0,
        library,
        title: title.clone(),
        action: choice.action,
        saves,
        moving,
    });
    let logged = Logged {
        action: choice.action,
        saves,
        title: &title,
        trashed: &trashed,
        moving,
        monitored: was_monitored,
        at,
    };
    let id = log(pool, s, &logged).await?;
    if let Some(last) = done.last_mut() {
        last.id = id;
    }
    Ok(if moving {
        Outcome::Moving
    } else {
        Outcome::Done(saves)
    })
}

fn skipped(s: &Suggestion, why: String) -> anyhow::Result<Outcome> {
    tracing::info!(
        kind = s.kind,
        id = s.id,
        why,
        "make room's automatic mode left a title alone"
    );
    Ok(Outcome::Skipped)
}

/// What's logged of one action.
struct Logged<'a> {
    action: Action,
    saves: i64,
    title: &'a str,
    trashed: &'a [i64],
    moving: bool,
    monitored: Option<bool>,
    /// When it was done, in Unix seconds.
    at: i64,
}

/// Logs one action, with the trash entries a removal made; its id.
async fn log(pool: &SqlitePool, s: &Suggestion, logged: &Logged<'_>) -> sqlx::Result<i64> {
    let mut tx = crate::db::write(pool).await?;
    let id = sqlx::query(
        "INSERT INTO make_room_auto_actions (library_id, kind, title_id, title, action, saves,
             acted_at, moving, monitored) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(s.library_id)
    .bind(s.kind)
    .bind(s.id)
    .bind(logged.title)
    .bind(action_name(logged.action))
    .bind(logged.saves.max(0))
    .bind(logged.at)
    .bind(logged.moving)
    .bind(logged.monitored)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    for entry in logged.trashed {
        sqlx::query("INSERT INTO make_room_auto_trash (action_id, trashed_file_id) VALUES (?, ?)")
            .bind(id)
            .bind(entry)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(id)
}
