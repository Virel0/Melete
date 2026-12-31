//! Files in the libraries: gone from disk, unreadable names or tags, and what a scan noted that
//! nothing uses.

use super::*;

/// Libraries: files gone from disk, and files whose names or tags couldn't be read. A file
/// removed on purpose stays listed as missing, so these are notes, not problems.
pub(super) async fn library_files(pool: &SqlitePool, found: &mut Found) -> anyhow::Result<()> {
    let libraries: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT l.id, l.name,
             (SELECT count(*) FROM media_files f
                 WHERE f.library_id = l.id AND f.missing_since IS NOT NULL)
             + (SELECT count(*) FROM music_tracks t
                 WHERE t.library_id = l.id AND t.missing_since IS NOT NULL)
             + (SELECT count(*) FROM book_editions e
                 WHERE e.library_id = l.id AND e.missing_since IS NOT NULL),
             (SELECT count(*) FROM media_files f
                 WHERE f.library_id = l.id AND f.missing_since IS NULL
                   AND f.series_id IS NOT NULL AND f.season IS NULL)
             + (SELECT count(*) FROM music_tracks t
                 WHERE t.library_id = l.id AND t.missing_since IS NULL AND t.tagged = 0)
             + (SELECT count(*) FROM book_editions e
                 WHERE e.library_id = l.id AND e.missing_since IS NULL
                   AND e.read_error IS NOT NULL)
         FROM libraries l ORDER BY l.name",
    )
    .fetch_all(pool)
    .await?;
    for (id, name, vanished) in sqlx::query_as::<_, (i64, String, i64)>(
        "SELECT id, name, vanished_files FROM libraries
         WHERE vanished_since IS NOT NULL AND configured = 1 ORDER BY name",
    )
    .fetch_all(pool)
    .await?
    {
        found.add(
            "system",
            Level::Problem,
            "files_vanished",
            format!(
                "{name}: {vanished} of its files weren't there at the last scan. If one of its disks \
                 is missing, bring it back and scan again. If you removed them, they're taken off \
                 the list after a day."
            ),
            vanished,
            Some(id),
        );
    }
    for (id, name, missing, unparsed) in libraries {
        if missing > 0 {
            found.add(
                "system",
                Level::Note,
                "files_missing",
                format!(
                    "{name}: {} missing from disk.",
                    plural(missing, "file is", "files are")
                ),
                missing,
                Some(id),
            );
        }
        if unparsed > 0 {
            found.add(
                "system",
                Level::Note,
                "files_unparsed",
                format!(
                    "{name}: {} couldn't be read for a season and episode, tags, or a book's own details.",
                    plural(unparsed, "file", "files")
                ),
                unparsed,
                Some(id),
            );
        }
    }
    Ok(())
}

/// Files in the libraries that nothing uses or that aren't what they look like, until an admin
/// dismisses them.
pub(super) async fn library_findings(pool: &SqlitePool, found: &mut Found) -> anyhow::Result<()> {
    let (all, telling) = crate::library::odd::waiting(pool).await?;
    if all > 0 {
        let level = if telling > 0 {
            Level::Waiting
        } else {
            Level::Note
        };
        found.add(
            "system",
            level,
            "library_findings",
            format!(
                "{} in the libraries that nothing uses, or that don't look right.",
                plural(all, "file", "files")
            ),
            all,
            None,
        );
    }
    Ok(())
}
