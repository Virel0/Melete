//! Reading the libraries' files apart from a scan: those kept twice, the fuller check, and
//! Pieria's reading beside ffprobe's.

use crate::{config::Config, jobs, library};

/// Starts the loops that read the libraries' files on their own time.
pub(crate) fn read_whole_files(pool: sqlx::SqlitePool, config: &Config) {
    tokio::spawn(find_same_files(pool.clone()));
    #[cfg(feature = "pieria")]
    tokio::spawn(compare_with_pieria(pool.clone(), config.ffprobe.clone()));
    tokio::spawn(check_whole_files(pool, config.ffmpeg.clone()));
}

/// Compares Pieria's reading of each film and episode with ffprobe's, while an admin has it on.
#[cfg(feature = "pieria")]
async fn compare_with_pieria(pool: sqlx::SqlitePool, ffprobe: std::path::PathBuf) {
    use crate::probe::pieria::checking;
    // Looked at often, so turning it on doesn't wait for the next scan; while it's off a look
    // is one read of the database.
    let every = std::time::Duration::from_secs(600);
    jobs::repeat_task(checking::TASK, every, &jobs::PIERIA_CHECK, || async {
        match checking::run(&pool, &ffprobe, &checking::program()).await {
            Ok(None) => {}
            Ok(Some(report)) => tracing::info!(
                matched = report.matched,
                differed = report.differed,
                refused = report.refused,
                later = report.later,
                "comparing Pieria with ffprobe stopped reading"
            ),
            Err(err) => tracing::warn!(
                error = format!("{err:#}"),
                "comparing Pieria with ffprobe stopped"
            ),
        }
    })
    .await;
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
