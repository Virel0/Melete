//! Album covers looked up by name, for albums in the library with no cover of their own (no
//! image in the folder, no picture in a track's tags) and none from the Cover Art Archive, such
//! as mixtapes MusicBrainz doesn't list: on only with `MELETE_COVERS_BY_NAME`. Deezer's search is
//! asked first and Apple's iTunes search only when Deezer has none ([`client`]); each learns the
//! album's artist and title and nothing else. A result is used only when its artist and title
//! are the album's, never a near one.
//!
//! Looked up in the background, a few albums a run ([`LOOKUPS`], [`GAP`] apart), never while a
//! page waits. Each album is asked about once: what was found, or that there's none, is kept
//! with the artist and title asked for, so a renamed album is asked about again, and a none is
//! believed for [`NONE_FOR`]. A failed lookup is kept nowhere, so a later run asks again. The
//! cover is kept in the music covers folder and served as the album's cover after the archive's.
//! Turned off, nothing more is looked up, and covers already found are still served: nothing
//! leaves the server for them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

pub mod client;

pub use client::{Client, Cover};

/// Albums one background run looks up at most.
pub const LOOKUPS: i64 = 20;
/// The time between two lookups of a run, so a run's requests aren't a burst.
pub const GAP: Duration = Duration::from_secs(5);
/// How often a background run looks up albums.
const EVERY: Duration = Duration::from_secs(3600);
/// How long neither service having a cover for an album is believed without asking again.
pub const NONE_FOR: i64 = 90 * 24 * 3600;
/// How long after the server starts the first run waits.
const HOLD: Duration = Duration::from_secs(5 * 60);

/// The folder found covers are kept in, under the music covers' folder.
pub fn folder(covers: &Path) -> PathBuf {
    covers.join("named")
}

/// The file album `album`'s cover with digest `digest` is kept in.
fn file(covers: &Path, album: i64, digest: &str) -> PathBuf {
    folder(covers).join(format!("{album}-{digest}.img"))
}

/// The cover kept for album `album`, if one was found for its artist and title as they are now:
/// a name that changes when the cover does, and its file.
///
/// # Errors
///
/// Fails when the database can't be read.
pub async fn kept(
    pool: &SqlitePool,
    covers: &Path,
    album: i64,
) -> sqlx::Result<Option<(String, PathBuf)>> {
    let digest: Option<String> = sqlx::query_scalar(
        "SELECT n.digest FROM album_named_covers n JOIN music_albums a ON a.id = n.album_id
         WHERE n.album_id = ? AND n.digest IS NOT NULL
             AND n.artist = a.artist_name AND n.title = a.title",
    )
    .bind(album)
    .fetch_optional(pool)
    .await?;
    Ok(digest.map(|d| (format!("named:{album}:{d}"), file(covers, album, &d))))
}

/// What a background run did.
#[derive(Debug, Default, PartialEq)]
pub struct Looked {
    /// Albums looked up, whatever was found.
    pub looked_up: usize,
    /// Of those, the ones a cover was found for.
    pub found: usize,
    /// Of those, the lookups that failed, kept nowhere so a later run asks again.
    pub failed: usize,
}

/// The albums to look up now, at most [`LOOKUPS`]: present, not a compilation, with an artist
/// and a title, no cover of their own and no archive cover, and (with MusicBrainz on) matching
/// tried already, since it may find the archive's; never asked about, asked about under
/// another name, or found to have none more than [`NONE_FOR`] ago. Never asked first, then
/// the longest ago.
async fn due(pool: &SqlitePool, now: i64) -> sqlx::Result<Vec<(i64, String, String)>> {
    let matching = crate::settings::value(pool, "MELETE_MUSICBRAINZ").await?;
    sqlx::query_as(
        "SELECT a.id, a.artist_name, a.title FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         LEFT JOIN album_named_covers n ON n.album_id = a.id
         WHERE a.missing_since IS NULL AND a.compilation = 0 AND a.cover_file IS NULL
             AND trim(a.title) <> '' AND trim(a.artist_name) <> ''
             AND lower(trim(a.artist_name)) NOT IN ('various artists', 'various', 'va')
             AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id
                 AND t.missing_since IS NULL AND t.has_picture = 1)
             AND coalesce(r.cover_front, 0) = 0
             AND (?1 IS NOT 'on' OR a.match_status IS NOT NULL)
             AND (n.album_id IS NULL OR n.artist <> a.artist_name OR n.title <> a.title
                 OR (n.digest IS NULL AND n.fetched_at < ?2))
         ORDER BY n.album_id IS NOT NULL, n.fetched_at, a.id
         LIMIT ?3",
    )
    .bind(matching)
    .bind(now - NONE_FOR)
    .bind(LOOKUPS)
    .fetch_all(pool)
    .await
}

/// Keeps what a lookup for `album` (asked as `artist` and `title`) found: the cover's file,
/// written through a temporary name so a half-written one is never served, and its row. A
/// cover kept before under another digest is deleted.
async fn keep(
    pool: &SqlitePool,
    covers: &Path,
    (album, artist, title): (i64, &str, &str),
    cover: Option<&Cover>,
    now: i64,
) -> anyhow::Result<()> {
    let digest = cover.map(|c| {
        let key = Sha256::digest(&c.bytes);
        key[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    });
    if let (Some(cover), Some(digest)) = (cover, &digest) {
        let path = file(covers, album, digest);
        let temporary = path.with_extension("partial");
        tokio::fs::create_dir_all(folder(covers)).await?;
        tokio::fs::write(&temporary, &cover.bytes).await?;
        tokio::fs::rename(&temporary, &path).await?;
    }
    let before: Option<String> =
        sqlx::query_scalar("SELECT digest FROM album_named_covers WHERE album_id = ?")
            .bind(album)
            .fetch_optional(pool)
            .await?
            .flatten();
    sqlx::query(
        "INSERT INTO album_named_covers (album_id, artist, title, source, digest, fetched_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (album_id) DO UPDATE SET artist = excluded.artist, title = excluded.title,
             source = excluded.source, digest = excluded.digest,
             fetched_at = excluded.fetched_at",
    )
    .bind(album)
    .bind(artist)
    .bind(title)
    .bind(cover.map(|c| c.source.as_str()))
    .bind(&digest)
    .bind(now)
    .execute(pool)
    .await?;
    if let Some(old) = before.filter(|old| Some(old) != digest.as_ref()) {
        let _ = tokio::fs::remove_file(file(covers, album, &old)).await;
    }
    Ok(())
}

/// Looks up, with the setting on, the albums [`due`] now, `gap` apart, and keeps what's found
/// in `covers` (the music covers' folder). Cover colours are woken when one was found.
///
/// # Errors
///
/// Fails when the database can't be read or written; a failed lookup is only counted.
pub async fn look_up_library(
    pool: &SqlitePool,
    client: &Client,
    covers: &Path,
    now: i64,
    gap: Duration,
) -> anyhow::Result<Looked> {
    if !crate::settings::covers_by_name(pool).await? {
        return Ok(Looked::default());
    }
    let mut looked = Looked::default();
    for (album, artist, title) in due(pool, now).await? {
        if looked.looked_up > 0 {
            tokio::time::sleep(gap).await;
        }
        looked.looked_up += 1;
        let cover = match client.find(&artist, &title).await {
            Ok(cover) => cover,
            Err(err) => {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "couldn't look up an album's cover by name"
                );
                looked.failed += 1;
                continue;
            }
        };
        let asked = (album, artist.as_str(), title.as_str());
        if let Err(err) = keep(pool, covers, asked, cover.as_ref(), now).await {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't keep an album's cover found by name"
            );
            looked.failed += 1;
            continue;
        }
        looked.found += usize::from(cover.is_some());
    }
    if looked.found > 0 {
        crate::jobs::COVERS.notify_one();
    }
    Ok(looked)
}

/// Deletes the files of covers no album keeps any more (an album gone from the database, or
/// one whose file was replaced and couldn't be deleted then).
///
/// # Errors
///
/// Fails when the database can't be read.
pub async fn forget_unkept(pool: &SqlitePool, covers: &Path) -> anyhow::Result<usize> {
    let Ok(mut entries) = tokio::fs::read_dir(folder(covers)).await else {
        return Ok(0);
    };
    let kept: std::collections::HashSet<String> = sqlx::query_scalar::<_, String>(
        "SELECT album_id || '-' || digest || '.img' FROM album_named_covers
         WHERE digest IS NOT NULL",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let mut forgotten = 0;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !kept.contains(&name) && tokio::fs::remove_file(entry.path()).await.is_ok() {
            forgotten += 1;
        }
    }
    Ok(forgotten)
}

/// Looks albums' covers up by name ([`look_up_library`]) once an hour and when an admin asks,
/// the first run a few minutes after the server starts; then forgets covers no album keeps.
pub async fn run(pool: SqlitePool, client: Arc<Client>, covers: PathBuf) {
    crate::jobs::repeat_task_after(
        "album-covers",
        HOLD,
        EVERY,
        &crate::jobs::ALBUM_COVERS,
        || async {
            let now = crate::db::unix_now();
            match look_up_library(&pool, &client, &covers, now, GAP).await {
                Ok(looked) if looked == Looked::default() => {}
                Ok(looked) => tracing::info!(
                    looked_up = looked.looked_up,
                    found = looked.found,
                    failed = looked.failed,
                    "looked up albums' covers by name"
                ),
                Err(err) => tracing::error!(
                    error = format!("{err:#}"),
                    "looking up albums' covers by name stopped"
                ),
            }
            if let Err(err) = forget_unkept(&pool, &covers).await {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "couldn't tidy covers found by name"
                );
            }
        },
    )
    .await;
}

#[cfg(test)]
pub mod testing;

#[cfg(test)]
mod tests;
