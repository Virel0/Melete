//! Checking what was imported for a show with its own audio choice, once its files are probed:
//! a release counted as having that language (a dual-audio one, say) whose file proves to lack
//! it is blocklisted, so it isn't grabbed again, and the files it was to replace are kept.

use super::*;
use crate::profiles::audio;

/// An imported download for a show with its own audio choice, not yet checked.
#[derive(sqlx::FromRow)]
struct Pending {
    id: i64,
    placed: String,
    updated_at: i64,
    series_id: Option<i64>,
    language: String,
}

/// Checks each imported download for a show with its own audio choice once the files it placed
/// are probed. One whose file is known to lack that language (every audio track's language
/// known, none of them it) is blocklisted, and the files it replaces are kept, with the reason.
/// A file whose languages aren't all known passes. Returns how many were blocklisted.
pub async fn check_audio(pool: &SqlitePool) -> anyhow::Result<usize> {
    let pending: Vec<Pending> = sqlx::query_as(
        "SELECT d.id, d.placed, d.updated_at, w.series_id,
                w.audio_language AS language
         FROM downloads d JOIN wanted_series w ON w.id = d.wanted_series_id
         WHERE d.state = 'imported' AND d.audio_checked_at IS NULL
           AND w.audio_language IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    let mut blocklisted = 0;
    for download in pending {
        let placed: Vec<PathBuf> = serde_json::from_str::<Vec<String>>(&download.placed)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let files: Vec<(String, String, Option<String>, bool)> = sqlx::query_as(
            "SELECT l.path, f.rel_path, p.info, coalesce(p.error IS NOT NULL, 0)
             FROM media_files f JOIN libraries l ON l.id = f.library_id
             LEFT JOIN media_probes p
                 ON p.file_id = f.id AND p.size = f.size AND p.modified_at = f.modified_at
             WHERE f.series_id = ? AND f.missing_since IS NULL",
        )
        .bind(download.series_id)
        .fetch_all(pool)
        .await?;
        let new: Vec<_> = files
            .iter()
            .filter(|(root, rel, _, _)| placed.contains(&Path::new(root).join(rel)))
            .collect();
        let unprobed = new.is_empty()
            || new
                .iter()
                .any(|(_, _, info, failed)| info.is_none() && !failed);
        if unprobed && unix_now() - download.updated_at < WAIT_SECONDS {
            continue;
        }
        let lacking = new.iter().find_map(|(_, rel, info, _)| {
            let known = audio::of_probe(info.as_deref()?)?;
            (!known.contains(&download.language)).then_some((rel, known))
        });
        if let Some((rel, known)) = lacking {
            let why = format!(
                "{rel} has no {} audio ({}), so the release is blocklisted",
                download.language,
                known.join(", ")
            );
            crate::blocklist::add(pool, crate::blocklist::From::Download(download.id)).await?;
            // Its replaced files kept: retiring passes over a download whose replaced files
            // are dealt with.
            sqlx::query(
                "UPDATE downloads SET
                     message = CASE WHEN replaces <> '[]' AND retired_at IS NULL
                                    THEN 'kept the old file: ' || ?1
                                    ELSE coalesce(message || '; ', '') || ?1 END,
                     retired_at = CASE WHEN replaces <> '[]' THEN coalesce(retired_at, ?2) END
                 WHERE id = ?3",
            )
            .bind(&why)
            .bind(unix_now())
            .bind(download.id)
            .execute(pool)
            .await?;
            blocklisted += 1;
        }
        sqlx::query("UPDATE downloads SET audio_checked_at = ? WHERE id = ?")
            .bind(unix_now())
            .bind(download.id)
            .execute(pool)
            .await?;
    }
    Ok(blocklisted)
}

/// Downloads retiring waits on: imported for a show with its own audio choice and not yet
/// checked for it, as a condition on `downloads`.
pub(super) const AUDIO_UNCHECKED: &str = "(audio_checked_at IS NULL AND EXISTS (
    SELECT 1 FROM wanted_series w
    WHERE w.id = downloads.wanted_series_id AND w.audio_language IS NOT NULL))";
