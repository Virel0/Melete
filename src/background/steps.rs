//! The steps of the scheduled housekeeping after a scan, each one function, in the order
//! `housekeeping` runs them.

use super::*;

/// Wakes the loops that work on what a scan found: music matching, analysis, cover colours,
/// composers and works, lyrics, and music titles' readings and English.
pub(super) fn wake_after_scanning() {
    // New albums are matched in their own loop: MusicBrainz's pace mustn't hold this one up.
    jobs::MUSIC.notify_one();
    jobs::ANALYSIS.notify_one();
    jobs::COVERS.notify_one();
    jobs::WORKS.notify_one();
    jobs::LYRICS.notify_one();
    jobs::TITLE_READINGS.notify_one();
    jobs::TITLE_TRANSLATIONS.notify_one();
}

/// Cleans the subtitle cache, fetched subtitles and seek-bar previews of what the scan found
/// gone or changed.
pub(super) async fn clean_caches(
    pool: &sqlx::SqlitePool,
    subtitle_cache: &std::path::Path,
    trickplay_dir: &std::path::Path,
) {
    // After the scan, so it judges against what's on disk now.
    match subtitles::clean_cache(pool, subtitle_cache).await {
        Ok(removed) if removed > 0 => tracing::info!(removed, "cleaned the subtitle cache"),
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't clean the subtitle cache"
        ),
    }
    match opensubtitles::clean_fetched(pool, subtitle_cache).await {
        Ok(removed) if removed > 0 => {
            tracing::info!(removed, "removed outdated fetched subtitles")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't remove outdated fetched subtitles"
        ),
    }
    match trickplay::clean(pool, trickplay_dir).await {
        Ok(removed) if removed > 0 => {
            tracing::info!(removed, "removed outdated seek-bar previews")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't remove outdated seek-bar previews"
        ),
    }
}

/// Links wanted titles to folders that are new, chooses orders, follows new seasons, then gives
/// seasons to anime numbered from the first episode.
pub(super) async fn link_and_number(pool: &sqlx::SqlitePool) {
    // New folders now scanned and matched: wanted titles that had none get theirs.
    match crate::want::link_folders(pool).await {
        Ok(linked) if linked > 0 => {
            tracing::info!(linked, "linked wanted titles to their new folders")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't link wanted titles to their folders"
        ),
    }
    // A series whose files fit one of its episode groups exactly follows it, before anything is
    // counted through its order.
    match crate::episode_order::decide(pool).await {
        Ok(switched) if switched > 0 => {
            tracing::info!(
                switched,
                "series switched to episode groups their files fit"
            )
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't choose series' episode orders"
        ),
    }
    // Seasons TMDB dated since their series were wanted, as the order now followed has them.
    match crate::want::follow_new_seasons(pool).await {
        Ok(followed) if followed > 0 => {
            tracing::info!(followed, "new seasons of wanted series are looked for")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(error = format!("{err:#}"), "couldn't list new seasons"),
    }
    // With shows matched and their episode lists in, anime numbered from the first episode
    // can be given seasons.
    number_episodes(pool).await;
}

/// Numbers episode files through the orders their shows follow ([`library::absolute::number`]):
/// after each scan, and once as the server starts, so what an earlier version numbered otherwise
/// is set right before anything is served.
pub(crate) async fn number_episodes(pool: &sqlx::SqlitePool) {
    match library::absolute::number(pool).await {
        Ok(numbered) if numbered > 0 => {
            tracing::info!(numbered, "numbered episodes from TMDB's lists")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(error = format!("{err:#}"), "couldn't number episodes"),
    }
}

/// Swaps the songs a scan found in for the playlist items that wait for them, in every
/// playlist, so every device syncs the track.
pub(super) async fn swap_in_arrived(pool: &sqlx::SqlitePool) {
    match crate::aoide::pending::resolve(pool, None).await {
        Ok(swapped) if swapped > 0 => {
            tracing::info!(swapped, "swapped arrived songs into playlists")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = ?err,
            "couldn't swap arrived songs into playlists"
        ),
    }
}

/// Wakes the loops that need probed and numbered episodes: intros and credits, seek-bar
/// previews, and subtitles for new imports.
pub(super) fn wake_after_probing() {
    // Episodes now probed and numbered, so their lengths and seasons are known: look for
    // intros and credits.
    jobs::SEGMENTS.notify_one();
    jobs::TRICKPLAY.notify_one();
    jobs::SAME_FILES.notify_one();
    jobs::PIERIA_CHECK.notify_one();
    jobs::IMPORT_SUBTITLES.notify_one();
}

/// Moves files replaced by upgrades to the trash, and empties the trash of old ones.
pub(super) async fn settle_upgrades(pool: &sqlx::SqlitePool) {
    // What was imported for a show with its own audio choice, checked for it first.
    match upgrades::check_audio(pool).await {
        Ok(blocklisted) if blocklisted > 0 => tracing::info!(
            blocklisted,
            "blocklisted downloads without their show's chosen audio"
        ),
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't check downloads for their show's chosen audio"
        ),
    }
    // Upgrades now scanned, probed and numbered: what they replaced goes to the trash.
    match upgrades::retire(pool).await {
        Ok(report) if report.trashed + report.kept > 0 => tracing::info!(
            trashed = report.trashed,
            kept = report.kept,
            "dealt with files replaced by upgrades"
        ),
        Ok(_) => {}
        Err(err) => {
            tracing::warn!(error = format!("{err:#}"), "couldn't retire replaced files")
        }
    }
    match upgrades::trash_collected(pool).await {
        Ok(chapters) if chapters > 0 => {
            tracing::info!(chapters, "moved chapters a volume holds to the trash")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't move the chapters volumes hold to the trash"
        ),
    }
    match upgrades::trash_bettered(pool).await {
        Ok(books) if books > 0 => {
            tracing::info!(books, "moved books replaced by better ones to the trash")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't move the books replaced by better ones to the trash"
        ),
    }
    record_forgotten(pool).await;
    match upgrades::purge(pool).await {
        Ok(deleted) if deleted > 0 => tracing::info!(deleted, "emptied the trash of old files"),
        Ok(_) => {}
        Err(err) => tracing::warn!(error = format!("{err:#}"), "couldn't empty the trash"),
    }
}

/// Lists what's in the trash folders without a record, once after a start and then once a day.
async fn record_forgotten(pool: &sqlx::SqlitePool) {
    static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let now = crate::db::unix_now();
    if now - LAST.load(std::sync::atomic::Ordering::Relaxed) < 24 * 3600 {
        return;
    }
    LAST.store(now, std::sync::atomic::Ordering::Relaxed);
    match upgrades::record_unrecorded(pool).await {
        Ok(files) if files > 0 => {
            tracing::info!(files, "listed files found in the trash without a record")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't look for files in the trash without a record"
        ),
    }
}

/// Forgets discovery posters, covers of music not in the library, artists' portraits,
/// diagnostics reports and searches remembered past their time.
pub(super) async fn forget_old(pool: &sqlx::SqlitePool, artwork_dir: &std::path::Path) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    forget_pictures(pool, artwork_dir, now).await;
    match diagnostics::prune(pool, now).await {
        Ok(deleted) if deleted > 0 => {
            tracing::info!(deleted, "deleted old diagnostics reports")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't delete old diagnostics reports"
        ),
    }
    match crate::search_memory::prune(pool, now).await {
        Ok(forgotten) if forgotten > 0 => tracing::info!(forgotten, "forgot old searches"),
        Ok(_) => {}
        Err(err) => tracing::warn!(error = format!("{err:#}"), "couldn't forget old searches"),
    }
}

/// Forgets the pictures of things not in the library past their time or beyond their most
/// kept, with their files, and who they were listed for past 30 days.
pub(crate) async fn forget_pictures(
    pool: &sqlx::SqlitePool,
    artwork_dir: &std::path::Path,
    now: i64,
) {
    let _no_keeping = crate::picture_listings::KEEPING.lock().await;
    match discover_posters::prune(pool, artwork_dir, now).await {
        Ok(forgotten) if forgotten > 0 => {
            tracing::info!(forgotten, "forgot posters of titles not in the library")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't forget posters of titles not in the library"
        ),
    }
    // Music's covers are kept under the artwork folder's `music` (`api::music_routes`).
    match crate::search_covers::prune(pool, &artwork_dir.join("music"), now).await {
        Ok(forgotten) if forgotten > 0 => {
            tracing::info!(forgotten, "forgot covers of music not in the library")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't forget covers of music not in the library"
        ),
    }
    match crate::deezer::pictures::prune(pool, &artwork_dir.join("music"), now).await {
        Ok(forgotten) if forgotten > 0 => {
            tracing::info!(forgotten, "forgot Deezer's pictures of music")
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't forget Deezer's pictures of music"
        ),
    }
    match crate::artist_portraits::prune(pool, &artwork_dir.join("music"), now).await {
        Ok(forgotten) if forgotten > 0 => tracing::info!(forgotten, "forgot artists' portraits"),
        Ok(_) => {}
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't forget artists' portraits"
        ),
    }
    // Every kind serves for the same 30 days.
    let before = now - crate::discover_posters::SERVED_FOR;
    if let Err(err) = crate::picture_listings::forget_older(pool, before).await {
        tracing::warn!(
            error = format!("{err:#}"),
            "couldn't forget who pictures were listed for"
        );
    }
}
