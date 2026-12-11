//! How long the local AI takes on this server, as last measured, so an admin sees what a model
//! costs here: each title's vector made in the background, and each search's description.

use serde::Serialize;
use sqlx::SqlitePool;

/// What was timed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Task {
    /// A title's vector, made in the background.
    Title,
    /// A search's description turned into a vector.
    Search,
}

/// The last measure of a task, by a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Timing {
    #[serde(skip)]
    pub model: String,
    pub task: Task,
    /// How many were done...
    pub items: i64,
    /// ...in this many milliseconds altogether.
    pub millis: i64,
    /// When.
    pub measured_at: i64,
}

/// Keeps how long `model` took for `items` of `task`, in place of the last measure.
///
/// # Errors
///
/// When the database can't be written.
#[cfg(any(feature = "local-ai", test))]
pub async fn note(
    pool: &SqlitePool,
    model: &str,
    task: Task,
    items: usize,
    took: std::time::Duration,
) -> sqlx::Result<()> {
    let (Ok(items), Ok(millis)) = (i64::try_from(items), i64::try_from(took.as_millis())) else {
        return Ok(());
    };
    if items == 0 {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO local_ai_timings (model, task, items, millis, measured_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (model, task) DO UPDATE SET items = excluded.items,
             millis = excluded.millis, measured_at = excluded.measured_at",
    )
    .bind(model)
    .bind(task)
    .bind(items)
    .bind(millis)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}

/// The last measures of `model`'s tasks, titles first.
///
/// # Errors
///
/// When the database can't be read.
pub async fn of(pool: &SqlitePool, model: &str) -> sqlx::Result<Vec<Timing>> {
    sqlx::query_as(
        "SELECT model, task, items, millis, measured_at FROM local_ai_timings
          WHERE model = ? ORDER BY task = 'search', task",
    )
    .bind(model)
    .fetch_all(pool)
    .await
}
