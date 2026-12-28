//! Looking for files kept twice.

use crate::{jobs, library};

/// Looks for files kept twice, woken after each scan and probe.
pub(crate) async fn find_same_files(pool: sqlx::SqlitePool) {
    let task = library::twice::TASK;
    jobs::repeat_task(task, jobs::EVERY, &jobs::SAME_FILES, || async {
        match library::twice::check(&pool).await {
            Ok(Some(report)) if report.read > 0 => tracing::info!(
                read = report.read,
                same = report.same,
                "looking for files kept twice finished"
            ),
            Ok(Some(_)) => {}
            Ok(None) => {
                tracing::warn!(
                    "a library isn't responding; files kept twice wait for the next look"
                )
            }
            Err(err) => tracing::error!(
                error = format!("{err:#}"),
                "looking for files kept twice stopped"
            ),
        }
    })
    .await;
}
