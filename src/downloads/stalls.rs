//! Stalled torrents: one Deluge says is downloading whose progress hasn't gone up for
//! [`STALLED_AFTER`] (since it was added, or last moved) is set aside and its title searched for
//! again, passing over its release. When another release is grabbed, the stalled torrent is
//! removed from Deluge with what it downloaded on the seedbox, and its release stays
//! blocklisted. One Deluge had before Melete asked for it isn't Melete's to remove: it's left in
//! Deluge with its data. Otherwise it goes back to downloading, so a rare title keeps its only copy, says
//! so, and is looked at again after as long, unless it's dead: no seeder seen by Deluge and no
//! progress for [`DEAD_AFTER`]. A dead torrent is removed from Deluge with what it downloaded on
//! the seedbox, its release stays blocklisted, and its download says no one is sharing it
//! (`dead_at`), so whoever asked for it is told nothing will come of it. Paused and queued
//! torrents aren't stalled; the library is never touched.

use super::*;
use crate::book_search::Target as Wanted;
use crate::search::Target;
use crate::transfer::{Again, search_again_for};

/// How long a downloading torrent may go without progress before another release is looked for.
pub const STALLED_AFTER: i64 = 4 * 3600;

/// How long a stalled torrent may go without a seeder and without progress before it's dead.
pub const DEAD_AFTER: i64 = 24 * 3600;

/// How often downloads are looked at for stalls.
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(sqlx::FromRow)]
struct Stalled {
    id: i64,
    infohash: String,
    wanted_movie_id: Option<i64>,
    wanted_series_id: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
    wanted_album_id: Option<i64>,
    wanted_book_id: Option<i64>,
    wanted_comic_id: Option<i64>,
    /// No seeder seen and no progress for [`DEAD_AFTER`].
    dead: bool,
    /// Whether Melete added it to Deluge, rather than finding it there.
    added_here: bool,
}

/// Looks for stalled torrents every few minutes, for as long as the server runs.
pub async fn watch_stalls(pool: SqlitePool, sources: crate::fulfil::Sources) {
    loop {
        tokio::time::sleep(CHECK_EVERY).await;
        if let Err(err) = replace_stalled(&pool, &sources).await {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't look for stalled downloads"
            );
        }
    }
}

/// Deals with each torrent stalled now; how many were replaced.
pub async fn replace_stalled(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
) -> anyhow::Result<usize> {
    let since = unix_now() - STALLED_AFTER;
    let stalled: Vec<Stalled> = sqlx::query_as(
        "SELECT id, infohash, wanted_movie_id, wanted_series_id, season, episode, wanted_album_id,
             wanted_book_id, wanted_comic_id, added_here,
             coalesce(seedless_since <= ?2, 0) AS dead
         FROM downloads
         WHERE state = 'downloading' AND source = 'torrent' AND infohash IS NOT NULL
           AND missing_since IS NULL AND message LIKE 'Downloading%'
           AND coalesce(progress_at, added_at) <= ?1
           AND (stall_checked_at IS NULL OR stall_checked_at <= ?1)
         ORDER BY id",
    )
    .bind(since)
    .bind(unix_now() - DEAD_AFTER)
    .fetch_all(pool)
    .await?;
    let mut replaced = 0;
    for download in stalled {
        if replace(pool, sources, &download).await? {
            replaced += 1;
        }
    }
    Ok(replaced)
}

/// Sets one stalled torrent aside and searches again; whether another release was grabbed.
async fn replace(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    download: &Stalled,
) -> anyhow::Result<bool> {
    let set_aside_at = unix_now();
    // Failed for now, so the search doesn't count it as on its way.
    let set_aside = sqlx::query(
        "UPDATE downloads SET state = 'failed', message = ?, updated_at = ?
         WHERE id = ? AND state = 'downloading'",
    )
    .bind(setting_aside())
    .bind(set_aside_at)
    .bind(download.id)
    .execute(pool)
    .await?
    .rows_affected();
    if set_aside == 0 {
        return Ok(false);
    }
    let title: String = sqlx::query_scalar("SELECT title FROM downloads WHERE id = ?")
        .bind(download.id)
        .fetch_one(pool)
        .await?;
    let listed_before = crate::blocklist::blocks(pool, &title, Some(&download.infohash)).await?;
    let entry = crate::blocklist::add(pool, crate::blocklist::From::Download(download.id)).await?;
    let again = match search(pool, sources, download).await {
        Ok(again) => again,
        Err(err) => Again::Not(format!("couldn't search again: {err:#}")),
    };
    match again {
        Again::Grabbed(other) => {
            drop_stalled(pool, sources, download, &other).await?;
            Ok(true)
        }
        Again::Not(why) if download.dead => {
            bury(pool, sources, download, &why).await?;
            Ok(false)
        }
        Again::Not(why) => {
            if !listed_before && let Some(entry) = entry {
                crate::blocklist::remove(pool, entry.id).await?;
            }
            keep_going(pool, download.id, &why, set_aside_at).await?;
            Ok(false)
        }
    }
}

/// A stalled torrent's message while it's set aside and its title searched for again.
fn setting_aside() -> String {
    format!(
        "no progress for {} hours; searching for another release",
        STALLED_AFTER / 3600
    )
}

/// Whether a download of the wanted series' season is set aside for stalling right now: failed
/// while its title is searched for again, it goes on downloading when nothing else is found.
pub(crate) async fn set_aside_in(
    pool: &SqlitePool,
    wanted_series_id: i64,
    season: i64,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM downloads d WHERE wanted_series_id = ?1 AND {}
                        AND state = 'failed' AND message = ?3)",
        super::brings_season("d", "?2")
    )))
    .bind(wanted_series_id)
    .bind(season)
    .bind(setting_aside())
    .fetch_one(pool)
    .await
}

/// Removes a stalled torrent from Deluge with what it downloaded, when Melete added it; what was
/// done, in words. One that was there before Melete asked for it is someone else's (another
/// program's, or added by hand), so it stays, its data too.
async fn take_out(sources: &crate::fulfil::Sources, download: &Stalled, with: &str) -> String {
    if !download.added_here {
        return "it was in Deluge before Melete asked for it, so it's left there".to_owned();
    }
    match &sources.pipeline {
        Some(pipeline) => match pipeline.deluge.remove(&download.infohash, true).await {
            Ok(_) => format!("it was removed from Deluge with {with}"),
            Err(err) => format!("Deluge couldn't remove it ({err}), so remove it there"),
        },
        None => "downloads are off, so it's still in Deluge".to_owned(),
    }
}

/// Another release was grabbed: the stalled torrent goes from Deluge with its data, and stays
/// failed, its release blocklisted.
async fn drop_stalled(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    download: &Stalled,
    other: &str,
) -> sqlx::Result<()> {
    let removed = take_out(sources, download, "its data").await;
    let hours = STALLED_AFTER / 3600;
    sqlx::query("UPDATE downloads SET message = ?, updated_at = ? WHERE id = ?")
        .bind(format!(
            "no progress for {hours} hours, so Melete grabbed {other} instead; {removed}, and the release is blocklisted"
        ))
        .bind(unix_now())
        .bind(download.id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// A dead torrent with nothing else to grab: it goes from Deluge with what it downloaded,
/// stays failed and blocklisted, and says no one is sharing it.
async fn bury(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    download: &Stalled,
    why: &str,
) -> sqlx::Result<()> {
    let removed = take_out(sources, download, "what it had").await;
    let hours = DEAD_AFTER / 3600;
    let now = unix_now();
    sqlx::query(
        "UPDATE downloads SET message = ?, dead_at = ?, updated_at = ? WHERE id = ? AND state = 'failed'",
    )
    .bind(format!(
        "no one is sharing it: Deluge found no seeder for {hours} hours and it made no progress, \
         so {removed}, and the release is blocklisted; nothing else could be grabbed ({why})"
    ))
    .bind(now)
    .bind(now)
    .bind(download.id)
    .execute(pool)
    .await
    .map(|_| ())
}

/// Nothing else was grabbed: the torrent goes back to downloading, saying why, until it's
/// looked at again; whether it did. Not when its series changed episode order since it was set
/// aside (`set_aside_at`): set aside, it wasn't on its way for the switch to wait for, so its
/// season and episode may no longer be what it holds. It stays failed, saying so.
pub(super) async fn keep_going(
    pool: &SqlitePool,
    id: i64,
    why: &str,
    set_aside_at: i64,
) -> sqlx::Result<bool> {
    let hours = STALLED_AFTER / 3600;
    let note = format!(
        "no progress for {hours} hours, but {why}, so it keeps going and is looked at again in {hours} hours"
    );
    let resumed = sqlx::query(
        "UPDATE downloads SET state = 'downloading', message = 'Downloading; ' || ?1,
             stall_note = ?1, stall_checked_at = ?2, updated_at = ?2
         WHERE id = ?3 AND state = 'failed'
           AND NOT EXISTS (SELECT 1 FROM wanted_series w JOIN series_orders o
                               ON o.series_tmdb_id = coalesce(w.tmdb_id,
                                   (SELECT t.tmdb_id FROM tmdb_series t WHERE t.tvdb_id = w.tvdb_id
                                    ORDER BY t.tmdb_id LIMIT 1))
                           WHERE w.id = downloads.wanted_series_id AND o.chosen_at >= ?4)",
    )
    .bind(&note)
    .bind(unix_now())
    .bind(id)
    .bind(set_aside_at)
    .execute(pool)
    .await?
    .rows_affected();
    if resumed == 0 {
        sqlx::query(
            "UPDATE downloads SET message = ?, updated_at = ? WHERE id = ? AND state = 'failed'",
        )
        .bind(format!(
            "no progress for {hours} hours, and its series changed episode order while it was \
             set aside, so it stays failed rather than be brought home as an episode numbered \
             otherwise"
        ))
        .bind(unix_now())
        .bind(id)
        .execute(pool)
        .await?;
    }
    Ok(resumed > 0)
}

/// Searches again for what the download was for: its movie or season, its album, or its
/// book or comic series.
async fn search(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    download: &Stalled,
) -> anyhow::Result<Again> {
    let target = match (
        download.wanted_movie_id,
        download.wanted_series_id,
        download.season,
    ) {
        (Some(id), _, _) => Some(Target::Movie(id)),
        (None, Some(id), Some(season)) => Some(Target::Series {
            id,
            season,
            episode: download.episode,
        }),
        _ => None,
    };
    if let Some(target) = target {
        return search_again_for(pool, sources, target).await;
    }
    match (
        download.wanted_album_id,
        download.wanted_book_id,
        download.wanted_comic_id,
    ) {
        (Some(album), ..) => search_album(pool, sources, album).await,
        (_, Some(book), _) => search_book(pool, sources, Wanted::Book(book)).await,
        (.., Some(comic)) => search_book(pool, sources, Wanted::Comic(comic)).await,
        _ => Ok(Again::Not(
            "it isn't for a wanted title any more, so nothing was searched for".into(),
        )),
    }
}

/// Searches again for a wanted album, still monitored, and grabs the best of what's found.
async fn search_album(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    album: i64,
) -> anyhow::Result<Again> {
    let monitored: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM wanted_albums WHERE id = ? AND monitored = 1)",
    )
    .bind(album)
    .fetch_one(pool)
    .await?;
    if !monitored {
        return Ok(Again::Not(
            "its album isn't monitored, so it wasn't searched for again".into(),
        ));
    }
    let client = crate::torznab::Client::new()?;
    let search_id =
        match crate::album_search::search(pool, &client, sources.slskd.as_deref(), album).await? {
            Ok(search_id) => search_id,
            Err(refused) => return Ok(Again::Not(format!("couldn't search again: {refused}"))),
        };
    let music = crate::artist_search::Sources {
        slskd: sources.slskd.clone(),
        pipeline: sources.pipeline.clone(),
    };
    let mut grabbed = Vec::new();
    crate::artist_search::grab_best(pool, &music, search_id, &mut grabbed).await?;
    Ok(
        match grabbed.into_iter().find(|g| g.download_id.is_some()) {
            Some(g) => Again::Grabbed(g.title),
            None => Again::Not("searched again; nothing else to grab yet".into()),
        },
    )
}

/// Searches again for a wanted book or comic, still monitored and still missing, and grabs the
/// best of what's found.
async fn search_book(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    target: Wanted,
) -> anyhow::Result<Again> {
    if !crate::book_search::still_missing(pool, target).await? {
        return Ok(Again::Not(
            "it isn't monitored or is in the library already, so it wasn't searched for again"
                .into(),
        ));
    }
    let client = crate::torznab::Client::new()?;
    let slskd = sources.slskd.as_deref();
    let search_id = match crate::book_search::search(pool, &client, slskd, target).await? {
        Ok(search_id) => search_id,
        Err(refused) => return Ok(Again::Not(format!("couldn't search again: {refused}"))),
    };
    let both = crate::artist_search::Sources {
        slskd: sources.slskd.clone(),
        pipeline: sources.pipeline.clone(),
    };
    let mut grabbed = Vec::new();
    crate::book_search::grab_best(pool, &both, search_id, &mut grabbed).await?;
    Ok(
        match grabbed.into_iter().find(|g| g.download_id.is_some()) {
            Some(g) => Again::Grabbed(g.title),
            None => Again::Not("searched again; nothing else to grab yet".into()),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Secret;
    use crate::rss::tests::{indexer, releases, setup, want_dune};

    const BEST: &str =
        "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR";
    const NEXT: &str = "Dune.Part.Two.2024.1080p.WEB-DL.DDP5.1.H.264-FLUX";

    async fn torrents() -> (crate::fulfil::Sources, deluge::testing::Shared) {
        let (url, fake) = deluge::testing::start().await;
        let pipeline = Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        };
        let sources = crate::fulfil::Sources {
            pipeline: Some(std::sync::Arc::new(pipeline)),
            ..crate::fulfil::Sources::default()
        };
        (sources, fake)
    }

    /// Dune wanted, the best of `listed` grabbed, and its download stuck at 0% for `hours`.
    async fn stuck(
        listed: &[&str],
        hours: i64,
    ) -> (
        SqlitePool,
        crate::fulfil::Sources,
        deluge::testing::Shared,
        i64,
    ) {
        let pool = setup().await;
        let dune = want_dune(&pool).await;
        let feed = indexer(&pool, "[2000]").await;
        let items: Vec<(&str, &str)> = listed.iter().map(|t| (*t, "")).collect();
        feed.lock().unwrap().0 = releases(&items);
        let (sources, fake) = torrents().await;
        let first = search_again_for(&pool, &sources, Target::Movie(dune))
            .await
            .unwrap();
        assert!(matches!(first, Again::Grabbed(ref t) if t == BEST));
        let id: i64 = sqlx::query_scalar(
            "UPDATE downloads SET message = 'Downloading', added_at = ? WHERE title = ? RETURNING id",
        )
        .bind(unix_now() - hours * 3600)
        .bind(BEST)
        .fetch_one(&pool)
        .await
        .unwrap();
        (pool, sources, fake, id)
    }

    #[tokio::test]
    async fn a_stalled_books_torrent_is_replaced_too() {
        const FIRST: &str = "Frank Herbert - Dune (1965) EPUB";
        const OTHER: &str = "Frank Herbert - Dune PDF";
        let pool = setup().await;
        sqlx::query(
            "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let feed = indexer(&pool, "[7020]").await;
        feed.lock().unwrap().0 = releases(&[(FIRST, ""), (OTHER, "")]);
        let (sources, _fake) = torrents().await;
        let first = search_book(&pool, &sources, Wanted::Book(4)).await.unwrap();
        assert!(matches!(first, Again::Grabbed(ref t) if t == FIRST));
        sqlx::query("UPDATE downloads SET message = 'Downloading', added_at = ?")
            .bind(unix_now() - 5 * 3600)
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 1);
        let after: Vec<(String, String, Option<i64>)> =
            sqlx::query_as("SELECT title, state, wanted_book_id FROM downloads ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(after[0], (FIRST.into(), "failed".into(), Some(4)));
        assert_eq!(after[1], (OTHER.into(), "downloading".into(), Some(4)));
        assert_eq!(blocked(&pool).await, [FIRST]);
    }

    async fn row(pool: &SqlitePool, id: i64) -> (String, String) {
        sqlx::query_as("SELECT state, message FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn blocked(pool: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar("SELECT title FROM blocklist")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_torrent_stuck_for_hours_is_replaced_by_another_release() {
        let (pool, sources, fake, id) = stuck(&[NEXT, BEST], 5).await;
        let hash: String = sqlx::query_scalar("SELECT infohash FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();

        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 1);

        let (state, message) = row(&pool, id).await;
        assert_eq!(state, "failed");
        assert!(
            message.contains(&format!("grabbed {NEXT} instead"))
                && message.contains("removed from Deluge with its data"),
            "{message}"
        );
        assert_eq!(fake.lock().unwrap().data_removed, [hash]);
        assert_eq!(blocked(&pool).await, [BEST]);
        let now: Vec<(String, String)> =
            sqlx::query_as("SELECT title, state FROM downloads WHERE id <> ?")
                .bind(id)
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(now, [(NEXT.to_owned(), "downloading".to_owned())]);
    }

    #[tokio::test]
    async fn with_nothing_else_to_grab_it_keeps_going_and_says_so() {
        let (pool, sources, fake, id) = stuck(&[BEST], 5).await;

        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 0);

        let (state, message) = row(&pool, id).await;
        assert_eq!(state, "downloading");
        assert!(
            message.starts_with("Downloading; no progress for 4 hours")
                && message.contains("nothing else to grab yet")
                && message.ends_with("looked at again in 4 hours"),
            "{message}"
        );
        assert!(fake.lock().unwrap().data_removed.is_empty());
        assert!(
            blocked(&pool).await.is_empty(),
            "its release isn't blocklisted"
        );
        // Not looked at again until another 4 hours have gone by.
        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 0);
        assert_eq!(
            fake.lock()
                .unwrap()
                .calls
                .iter()
                .filter(|c| c.contains("remove"))
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn a_dead_torrent_with_nothing_else_is_removed_and_says_no_one_is_sharing_it() {
        let (pool, sources, fake, id) = stuck(&[BEST], 30).await;
        // No seeder seen for a day: dead.
        sqlx::query("UPDATE downloads SET seedless_since = ? WHERE id = ?")
            .bind(unix_now() - DEAD_AFTER - 60)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let hash: String = sqlx::query_scalar("SELECT infohash FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();

        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 0);

        let (state, message) = row(&pool, id).await;
        assert_eq!(state, "failed");
        assert!(
            message.starts_with("no one is sharing it")
                && message.contains("removed from Deluge")
                && message.contains("nothing else to grab yet"),
            "{message}"
        );
        assert_eq!(fake.lock().unwrap().data_removed, [hash]);
        assert_eq!(blocked(&pool).await, [BEST], "not grabbed again");
        // Whoever asked for it is told.
        let dune: i64 = sqlx::query_scalar("SELECT wanted_movie_id FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let progress = crate::progress::of(&pool, "movie", dune)
            .await
            .unwrap()
            .unwrap();
        assert!(progress.dead, "{progress:?}");
        assert!(
            progress
                .message
                .is_some_and(|m| m.contains("no one is sharing it")),
        );
        // Without a seeder for less than a day it keeps going, as a stalled one does.
        let (pool, sources, _fake, id) = stuck(&[BEST], 30).await;
        sqlx::query("UPDATE downloads SET seedless_since = ? WHERE id = ?")
            .bind(unix_now() - 3600)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(replace_stalled(&pool, &sources).await.unwrap(), 0);
        assert_eq!(row(&pool, id).await.0, "downloading");
    }

    /// One Deluge had before Melete asked for it (another program's, or added by hand) is never
    /// removed there, whether something else is grabbed or it's dead.
    #[tokio::test]
    async fn a_stalled_torrent_that_was_in_deluge_already_stays_there() {
        for (listed, state) in [(&[NEXT, BEST][..], "replaced"), (&[BEST][..], "dead")] {
            let (pool, sources, fake, id) = stuck(listed, 30).await;
            sqlx::query("UPDATE downloads SET added_here = 0, seedless_since = ? WHERE id = ?")
                .bind(unix_now() - DEAD_AFTER - 60)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            let before = fake.lock().unwrap().torrents.len();

            let replaced = replace_stalled(&pool, &sources).await.unwrap();

            assert_eq!(replaced, listed.len() - 1, "{state}");
            let (failed, message) = row(&pool, id).await;
            assert_eq!(failed, "failed", "{state}");
            assert!(message.contains("so it's left there"), "{message}");
            let fake = fake.lock().unwrap();
            assert!(fake.data_removed.is_empty(), "{state}");
            assert_eq!(fake.torrents.len(), before + replaced, "{state}");
        }
    }

    #[tokio::test]
    async fn a_moving_paused_or_young_torrent_is_left_alone() {
        let (pool, sources, _fake, id) = stuck(&[NEXT, BEST], 5).await;
        for (message, added_hours, moved_hours) in [
            ("Downloading", 5, Some(1)),
            ("Paused", 5, None),
            ("Queued", 5, None),
            ("Downloading", 3, None),
        ] {
            sqlx::query(
                "UPDATE downloads SET message = ?, added_at = ?, progress_at = ? WHERE id = ?",
            )
            .bind(message)
            .bind(unix_now() - added_hours * 3600)
            .bind(moved_hours.map(|h: i64| unix_now() - h * 3600))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
            assert_eq!(
                replace_stalled(&pool, &sources).await.unwrap(),
                0,
                "{message}"
            );
            assert_eq!(row(&pool, id).await.0, "downloading", "{message}");
        }
        assert!(blocked(&pool).await.is_empty());
    }

    /// A series' torrent set aside while its series changed episode order wasn't on its way for
    /// the switch to wait for: it stays failed rather than come home numbered for the old order.
    #[tokio::test]
    async fn a_torrent_set_aside_across_a_switch_stays_failed() {
        let pool = setup().await;
        sqlx::query(
            "INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (100, 200, 'Some Anime', 0);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type, source, added_at)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', 'manual', 0);
             INSERT INTO downloads (id, infohash, title, wanted_series_id, season, episode, decision,
                     state, added_at, updated_at)
                 VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Some Anime - 13', 1, 1, 13,
                     '{}', 'failed', 0, 0),
                        (2, 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'Some Anime - 14', 1, 1, 14,
                     '{}', 'failed', 0, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let set_aside_at = unix_now() - 60;
        // Before any switch, it keeps going.
        assert!(
            keep_going(&pool, 2, "nothing else", set_aside_at)
                .await
                .unwrap()
        );
        sqlx::query(
            "INSERT INTO series_orders (series_tmdb_id, group_id, chosen_by, chosen_at)
             VALUES (100, NULL, 'admin', unixepoch())",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            !keep_going(&pool, 1, "nothing else", set_aside_at)
                .await
                .unwrap()
        );
        let (state, message) = row(&pool, 1).await;
        assert_eq!(state, "failed");
        assert!(message.contains("changed episode order"), "{message}");
    }
}
