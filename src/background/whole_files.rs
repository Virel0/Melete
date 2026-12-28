//! Reading the libraries' files whole: those kept twice, and the fuller check.

use crate::{jobs, library};

/// Starts the two loops that read files whole.
pub(crate) fn read_whole_files(pool: sqlx::SqlitePool, ffmpeg: std::path::PathBuf) {
    tokio::spawn(find_same_files(pool.clone()));
    tokio::spawn(check_whole_files(pool, ffmpeg));
}

/// Looks for files kept twice, woken after each scan and probe.
async fn find_same_files(pool: sqlx::SqlitePool) {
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

/// Runs the fuller check of the libraries while an admin has it on.
async fn check_whole_files(pool: sqlx::SqlitePool, ffmpeg: std::path::PathBuf) {
    let task = library::full_check::TASK;
    jobs::repeat_task(task, jobs::EVERY, &jobs::FULL_CHECK, || async {
        match library::full_check::run(&pool, &ffmpeg).await {
            Ok(None) => {}
            Ok(Some(report)) => tracing::info!(
                read = report.read,
                damaged = report.damaged,
                passed = report.passed,
                finished = report.finished,
                "the fuller check of the libraries stopped reading"
            ),
            Err(err) => tracing::error!(
                error = format!("{err:#}"),
                "the fuller check of the libraries stopped"
            ),
        }
    })
    .await;
}
