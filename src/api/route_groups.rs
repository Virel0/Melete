//! The API's routes in groups, merged in order by [`super::server_with`].

use super::*;

/// MusicBrainz, and Wikidata and Commons beside it for artists' portraits; each there only with
/// MusicBrainz on.
pub(super) struct MusicLookups {
    pub(super) musicbrainz: Option<Arc<crate::musicbrainz::Client>>,
    pub(super) wikimedia: Option<Arc<crate::wikimedia::Client>>,
}

/// Music's library, home, recent contexts, pins, collections, likes, mixes, playing, plays and transitions.
pub(super) fn music_routes(
    router: Router,
    pool: &SqlitePool,
    artwork_dir: &std::path::Path,
    (coverart, wikimedia): (
        Option<Arc<crate::coverart::Client>>,
        Option<Arc<crate::wikimedia::Client>>,
    ),
    converter: Arc<crate::music_convert::Converter>,
) -> Router {
    router
        .merge(music_home::routes(pool.clone(), coverart.is_some()))
        .merge(music_for_you::routes(pool.clone()))
        .merge(music_pins::routes(pool.clone(), coverart.is_some()))
        .merge(music_mixes::routes(pool.clone()))
        .merge(music_household::routes(pool.clone()))
        .merge(music_likes::routes(pool.clone(), coverart.is_some()))
        .merge(music_replay::routes(pool.clone(), coverart.is_some()))
        .merge(rankings::routes(pool.clone(), coverart.is_some()))
        .merge(year_replay::routes(pool.clone(), coverart.is_some()))
        .merge(music_flags::routes(pool.clone()))
        .merge(music_collections::routes(pool.clone()))
        .merge(music_recent::routes(pool.clone(), coverart.is_some()))
        .merge(music::routes_picturing(
            pool.clone(),
            artwork_dir.join("music"),
            coverart,
            wikimedia,
            crate::deezer::shared(),
        ))
        .merge(music_play::routes(pool.clone(), converter))
        .merge(music_plays::routes(pool.clone()))
        .merge(music_queue::routes(pool.clone()))
        .merge(music_transitions::routes(pool.clone()))
}

/// Lyrics and their translation, matching music to MusicBrainz, music profiles, and Aoide's
/// routes.
pub(super) fn lyrics_matching_and_aoide(
    router: Router,
    pool: &SqlitePool,
    data_dir: &std::path::Path,
    lyrics: Option<Arc<crate::lrclib::Client>>,
    translator: Option<Arc<crate::libretranslate::Client>>,
    musicbrainz: &Option<Arc<crate::musicbrainz::Client>>,
) -> Router {
    router
        .merge(music_lyrics::with_translation(
            pool.clone(),
            lyrics,
            translator,
        ))
        .merge(music_match::routes(pool.clone(), musicbrainz.clone()))
        .merge(music_profiles::routes(pool.clone()))
        .merge(aoide::routes(pool.clone(), data_dir.to_path_buf()))
        .merge(aoide_library::routes(pool.clone()))
        .merge(aoide_match::routes(pool.clone()))
        .merge(aoide_sound::routes(pool.clone()))
        .merge(aoide_next::routes(pool.clone()))
}

/// Titles' artwork and media, importing from the arrs, releases, quality
/// profiles, indexers, searching, and songs.
pub(super) fn title_routes(
    router: Router,
    pool: &SqlitePool,
    artwork_dir: PathBuf,
    images: tmdb::Images,
    artwork: title_artwork::ArtworkState,
    tmdb: &Option<Arc<tmdb::Client>>,
    slskd: &Option<Arc<crate::slskd::Client>>,
) -> Router {
    let covers = artwork_dir.join("book-covers");
    router
        .merge(title_artwork::routes_from(artwork.clone()))
        .merge(media::routes_with(
            pool.clone(),
            artwork_dir,
            images,
            artwork,
        ))
        .merge(credits::routes(pool.clone()))
        .merge(import::routes(pool.clone(), tmdb.clone()))
        .merge(releases::routes(pool.clone()))
        .merge(profiles::routes(pool.clone()))
        .merge(indexers::routes(pool.clone()))
        .merge(manage::routes(pool.clone()))
        .merge(search::routes(pool.clone(), tmdb.clone(), slskd.clone()))
        .merge(songs::routes(pool.clone()))
        .merge(wanted_books::routes(pool.clone()))
        .merge(books_managed::routes(pool.clone()))
        .merge(book_releases::routes(pool.clone()))
        .merge(book_search::routes(
            pool.clone(),
            crate::open_library::shared(),
        ))
        .merge(book_covers::routes(
            pool.clone(),
            crate::open_library::shared(),
            covers,
        ))
        .merge(manga_search::routes(
            pool.clone(),
            crate::mangaupdates::shared(),
        ))
}

/// Reading books and comics, with the one limiter for wrong keys, and adding files of one's own.
pub(super) fn book_routes(
    pool: &SqlitePool,
    data_dir: &std::path::Path,
    ffmpeg: PathBuf,
    kept: &Kept,
) -> Router {
    books::routes_counting(pool.clone(), data_dir, ffmpeg, kept.limiter.clone()).merge(
        book_uploads::routes(
            pool.clone(),
            crate::books::uploads::folder(data_dir),
            kept.book_uploads.clone(),
        ),
    )
}

/// What a signed-in user keeps and does: progress, languages, favourites, playlists, events,
/// listening together, devices on Melete's own tunnel (and its peers, for admins), signing in
/// through a provider, AI searches and the local AI's models; and what each user may see,
/// which admins set.
pub(super) fn account_routes(
    router: Router,
    pool: &SqlitePool,
    kept: &Kept,
    oidc_client: Option<Arc<crate::oidc::Client>>,
    limiter: Arc<crate::auth::LoginLimiter>,
    (ai_client, models): (Option<Arc<crate::ai::Client>>, PathBuf),
) -> Router {
    router
        .merge(progress::routes(pool.clone()))
        .merge(languages::routes(pool.clone()))
        .merge(preferences::routes(pool.clone()))
        .merge(own_history::routes(pool.clone()))
        .merge(watch_stats::routes(pool.clone()))
        .merge(reading_stats::routes(pool.clone()))
        .merge(listening_stats::routes(pool.clone()))
        .merge(reading::routes(pool.clone()))
        .merge(favourites::routes(pool.clone()))
        .merge(filler_skip::routes(pool.clone()))
        .merge(access::routes(pool.clone()))
        .merge(playlists::routes(pool.clone()))
        .merge(avatars::routes(pool.clone()))
        .merge(events::routes_with(
            pool.clone(),
            models.clone(),
            kept.quick_connect.clone(),
        ))
        .merge(listen::routes_with(pool.clone(), kept.join_codes.clone()))
        .merge(parties::routes(pool.clone()))
        .merge(watch_parties::routes_with(
            pool.clone(),
            kept.join_codes.clone(),
            kept.tunnel.clone(),
        ))
        .merge(tunnel_devices::routes(pool.clone(), kept.tunnel.clone()))
        .merge(tunnel_peers::routes(pool.clone(), kept.tunnel.clone()))
        .merge(koreader::routes(pool.clone(), limiter.clone()))
        .merge(firewall::routes(auth::AppState {
            pool: pool.clone(),
            limiter: limiter.clone(),
        }))
        .merge(oidc::routes(pool.clone(), oidc_client, limiter))
        .merge(local_ai::routes_with(
            pool.clone(),
            models.clone(),
            kept.model_downloads.clone(),
        ))
        .merge(ai::routes_with(
            pool.clone(),
            ai_client,
            kept.ai_searches.clone(),
            (kept.local_ai.clone(), models),
        ))
}

/// What's wanted and how it's got: removals, requests, artist and missing searches, RSS,
/// downloads, and import lists.
pub(super) fn wanting_routes(
    router: Router,
    pool: &SqlitePool,
    tmdb: &Option<Arc<tmdb::Client>>,
    music: MusicLookups,
    slskd: &Option<Arc<crate::slskd::Client>>,
    (downloads, watch): (Option<Arc<crate::downloads::Pipeline>>, &downloads::Watch),
    list_sources: Option<crate::lists::Sources>,
) -> Router {
    let MusicLookups {
        musicbrainz,
        wikimedia,
    } = music;
    router
        .merge(wanted_removed::routes(
            pool.clone(),
            tmdb.clone(),
            musicbrainz.clone(),
        ))
        .merge(manage::selection_routes(
            pool.clone(),
            tmdb.clone(),
            musicbrainz.clone(),
        ))
        .merge(requests::routes_finding(
            pool.clone(),
            musicbrainz.clone(),
            crate::fulfil::Sources {
                tmdb: tmdb.clone(),
                slskd: slskd.clone(),
                pipeline: downloads.clone(),
                musicbrainz,
            },
            wikimedia,
            crate::deezer::shared(),
        ))
        .merge(artist_search::routes(
            pool.clone(),
            crate::artist_search::Sources {
                slskd: slskd.clone(),
                pipeline: downloads.clone(),
            },
        ))
        .merge(missing_searches::routes(
            pool.clone(),
            crate::search_missing::Sources {
                tmdb: tmdb.clone(),
                slskd: slskd.clone(),
                pipeline: downloads.clone(),
                pace: crate::search_missing::PACE,
            },
        ))
        .merge(rss::routes(pool.clone(), tmdb.clone(), downloads.clone()))
        .merge(wrong_file::routes(
            pool.clone(),
            crate::fulfil::Sources {
                tmdb: tmdb.clone(),
                slskd: None,
                pipeline: downloads.clone(),
                musicbrainz: None,
            },
        ))
        .merge(runtime_checks::routes(pool.clone()))
        .merge(library_findings::routes(pool.clone()))
        .merge(high_frame_rate::routes(pool.clone()))
        .merge(make_room::routes(pool.clone()))
        .merge(unstyled_subtitles::routes(pool.clone()))
        .merge(downloads::routes_with(
            pool.clone(),
            downloads,
            slskd.clone(),
            watch,
        ))
        .merge(lists::routes(pool.clone(), list_sources))
}

/// The calendar, matching titles, playback, next up, the speed test, diagnostics, the
/// blocklist, admin health, segments, discovery, subtitles, transcoding, and the web
/// UI.
pub(super) fn watching_routes(
    router: Router,
    pool: SqlitePool,
    tmdb: Option<Arc<tmdb::Client>>,
    ffprobe: PathBuf,
    ffmpeg: PathBuf,
    transcoder: Arc<crate::transcode::Transcoder>,
    subtitle_cache: PathBuf,
) -> Router {
    router
        .merge(calendar::routes(pool.clone()))
        .merge(matching::routes(pool.clone(), tmdb.clone()))
        .merge(episode_orders::routes(pool.clone(), tmdb.clone()))
        .merge(playback::routes_with(
            pool.clone(),
            ffprobe.clone(),
            subtitle_cache.clone(),
        ))
        .merge(next_up::routes(pool.clone()))
        .merge(speedtest::routes(pool.clone()))
        .merge(diagnostics::routes(pool.clone()))
        .merge(blocklist::routes(pool.clone()))
        .merge(admin_health::routes_with(
            pool.clone(),
            Some(transcoder.clone()),
        ))
        .merge(outgoing::routes(pool.clone()))
        .merge(segments::routes(pool.clone()))
        .merge(discover::routes(pool.clone(), tmdb))
        .merge(subtitles::routes(
            pool.clone(),
            ffprobe.clone(),
            ffmpeg,
            subtitle_cache.clone(),
        ))
        .merge(web::routes())
        .merge(party_guests::routes(pool.clone(), ffprobe.clone()))
        .merge(transcode::routes(pool, ffprobe, transcoder, subtitle_cache))
}
