//! Deluge's label for what Melete adds: the Label plugin turned on, the label made with
//! Melete's folder as where its finished torrents go, new torrents downloading into that
//! folder, and the label given to every torrent Melete added, those added before included.
//! A torrent that was in Deluge before Melete grabbed it never gets the label: the label says
//! a torrent is Melete's own.

use super::*;

/// Deluge's folder for what Melete downloads (`MELETE_DELUGE_FOLDER`): new torrents download
/// there, and the label moves finished ones there. Empty: Deluge's own folders.
pub const FOLDER_SETTING: &str = "MELETE_DELUGE_FOLDER";

/// Melete's folder on the download server as the setting says, when it's one Melete can use:
/// absolute, not the root, with no `..`, and, with SFTP set up, inside the folder
/// `MELETE_SEEDBOX_PATHS` maps, or finished downloads couldn't be copied home. None otherwise,
/// so torrents stay where Deluge puts them.
pub async fn folder(
    pool: &SqlitePool,
    seedbox: Option<&crate::seedbox::Seedbox>,
) -> sqlx::Result<Option<String>> {
    let Some(set) = crate::settings::value(pool, FOLDER_SETTING).await? else {
        return Ok(None);
    };
    let folder = set.trim().trim_end_matches('/');
    if folder.is_empty() {
        return Ok(None);
    }
    let usable = folder.starts_with('/')
        && !folder.split('/').any(|part| part == ".." || part == ".")
        && !folder.contains("//")
        && !deluge::streaming::reserved(folder);
    let copied_home = seedbox.is_none_or(|s| {
        s.sftp_path(folder)
            .is_some_and(|p| !deluge::streaming::reserved(&p))
    });
    if !usable || !copied_home {
        tracing::warn!(
            setting = FOLDER_SETTING,
            "isn't an absolute folder inside the one MELETE_SEEDBOX_PATHS maps; \
             torrents stay in Deluge's own folders"
        );
        return Ok(None);
    }
    Ok(Some(folder.to_owned()))
}

/// Sets up Melete's label in Deluge for the folder as it stands, then gives it to every
/// torrent Melete added that doesn't have it yet; returns how many it labelled. A torrent
/// Deluge no longer has is noted as such and not asked about again.
pub async fn tend_labels(pool: &SqlitePool, pipeline: &Pipeline) -> anyhow::Result<usize> {
    let folder = folder(pool, pipeline.seedbox.as_ref()).await?;
    pipeline.deluge.set_up_label(folder.as_deref()).await?;
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, infohash FROM downloads
         WHERE source = 'torrent' AND added_here = 1 AND labelled IS NULL
           AND infohash IS NOT NULL AND deluge_removed IS NULL
         ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let mut labelled = 0;
    for (id, hash) in rows {
        let outcome = match pipeline.deluge.label(&hash).await {
            Ok(true) => "set",
            Ok(false) => "absent",
            Err(err) => {
                tracing::warn!(download = id, error = %err, "couldn't label a torrent in Deluge");
                continue;
            }
        };
        sqlx::query("UPDATE downloads SET labelled = ? WHERE id = ? AND labelled IS NULL")
            .bind(outcome)
            .bind(id)
            .execute(pool)
            .await?;
        if outcome == "set" {
            labelled += 1;
        }
    }
    Ok(labelled)
}

#[cfg(test)]
mod tests;
