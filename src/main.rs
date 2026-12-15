//! The `melete` binary: a command given on the command line (see `cli`), or else the server:
//! the config and database, the background work, and the API until Ctrl+C or SIGTERM.

// Outside tests, a function over 100 lines (clippy.toml) or a bare `unwrap` fails the build:
// split long functions into named steps, and say with `expect` why a value can't be missing.
#![deny(clippy::too_many_lines, clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::too_many_lines, clippy::unwrap_used))]

mod access;
mod acme;
mod admin_health;
mod ai;
mod ai_picks;
mod album_fix;
mod album_search;
mod alerts;
mod aoide;
mod api;
mod arr;
mod artist_portraits;
mod artist_search;
mod auth;
mod avatars;
mod backdrop_focus;
mod background;
mod backup;
mod blocklist;
mod books;
mod calendar;
mod classical;
mod cli;
mod collection;
mod config;
mod cover_colours;
mod coverart;
mod db;
mod deluge;
mod desec;
mod diagnostics;
mod discover_posters;
mod disk;
mod downloads;
mod episode_order;
mod filler;
mod flaresolverr;
mod follow;
mod for_you;
mod fulfil;
mod gluetun;
mod healthcheck;
mod history;
mod imdb;
mod import;
mod indexers;
mod jellyfin;
mod jellyfin_import;
mod jobs;
mod languages;
mod library;
mod libretranslate;
mod listen;
mod listenbrainz;
mod lists;
mod live;
mod local_ai;
mod logging;
mod lrclib;
mod lyrics;
mod make_room;
mod manage;
mod metadata;
mod mixes;
mod music_convert;
mod music_match;
mod music_profiles;
mod music_release;
mod music_requests;
mod music_spatial;
mod musicbrainz;
mod named_covers;
mod offline;
mod oidc;
mod opensubtitles;
mod own_service;
mod party;
mod picture_listings;
mod playlist_import;
mod plays;
mod probe;
mod profiles;
mod progress;
mod proxy;
mod qr;
mod quick_connect;
mod ratings;
mod release;
mod request_search;
mod requests;
mod romanise;
mod rottentomatoes;
mod rss;
mod runtime_checks;
mod search;
mod search_covers;
mod search_keys;
mod search_memory;
mod search_missing;
mod secrets;
mod seedbox;
mod segments;
mod service_check;
mod settings;
mod single_songs;
mod slskd;
mod song_search;
mod song_youtube;
mod soulseek;
mod soulseek_again;
mod soulseek_downloads;
mod soulseek_import;
mod sound;
mod stems;
mod subtitles;
mod sweep;
mod tasks;
mod tls;
mod tmdb;
mod tmdb_status;
mod torznab;
mod track_artists;
mod track_picks;
mod trailers;
mod transcode;
mod transfer;
mod trickplay;
mod tunnel;
mod two_factor;
mod upgrades;
mod want;
mod wanted_edit;
mod wanted_removed;
mod watch_party;
mod ways_in;
mod wikimedia;

use std::sync::Arc;

use anyhow::{Context, bail};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    jobs::note_start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A PDF read or drawn in a process of its own (`books::pdf`) ends here, before the log
    // starts: that process's standard output is its answer, and nothing else may be written
    // there (a library's warning, carried into the log, would be).
    if let Some(code) = books::pdf::child(&args) {
        std::process::exit(code);
    }
    logging::init();
    // The usage when that's what's asked for, with nothing opened; then, before anything else,
    // an image put on another service's variable stops here, saying so.
    if cli::help(&args) {
        return Ok(());
    }
    // The image's healthcheck (asking the running server) ends here, opening nothing.
    cli::quick_commands(&args);
    own_service::check()?;
    if show_seedbox_host_key(&args).await? {
        return Ok(());
    }

    if cli::restore_command(&args).await? {
        return Ok(());
    }
    // The environment says where the database is; what the web UI set is in it. The server
    // holds the data folder's lock while it runs, so a restore can't replace its database.
    let data_dir = config::Config::data_dir_from_env();
    let _lock = if args.is_empty() {
        Some(backup::restore::lock(&data_dir)?)
    } else {
        None
    };
    let pool = db::open(&data_dir).await?;
    if !args.is_empty() {
        return cli::run_command(&pool, &args).await;
    }
    // Before anything reads a secret: the key is loaded, and every stored secret opens with it.
    secrets::install(secrets::startup::prepare(&pool, &data_dir).await?)?;
    let config = settings::load(&pool).await?;
    // Artist searches a restart cut off would otherwise show as running for ever. Not for a
    // command run beside the server, whose searches are still running.
    artist_search::recover(&pool).await?;
    search_missing::recover(&pool).await?;
    sweep::recover(&pool).await?;
    library::progress::recover(&pool).await?;
    // Listens from an Aoide import, or pushed before this version, into the play history.
    plays::catch_up_or_log(&pool).await;

    warn_without_users(&pool).await?;
    let libraries = library::sync_config(&pool, &config.libraries).await?;
    library::sync_categories(&pool, &config.libraries, &config.library_categories).await?;
    if libraries.is_empty() {
        tracing::warn!("no libraries configured; set MELETE_LIBRARY_<NAME>=<kind>:<path>");
    }
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("binding {}", config.bind))?;
    tracing::info!(addr = %config.bind, version = env!("CARGO_PKG_VERSION"), "listening");

    let transcoder = start_transcoder(&config)?;
    log_ways_in(&config.ways_in);
    start_stems(&pool, &config, &transcoder);
    local_ai::start(&pool, &config.data_dir, &config.ffmpeg, &transcoder);
    // Compressing for Make room: only what an admin queued, never while video is converted.
    tokio::spawn(make_room::compressing::run(
        pool.clone(),
        transcoder.clone(),
        config.ffprobe.clone(),
    ));
    // Make room's automatic mode: does nothing until an admin turns it on and sets a level.
    tokio::spawn(make_room::auto::run(pool.clone()));
    remove_made_motion_covers(&config.data_dir);
    start_trailers(&pool, &config, &transcoder).await;
    // Copies are made behind live conversions; the setting is read as each is due.
    tokio::spawn(offline::work(
        pool.clone(),
        offline::Tools {
            transcoder: transcoder.clone(),
            root: offline::folder(&config.transcode_dir),
            subtitle_cache: config.data_dir.join("subtitles"),
        },
    ));
    // The outside services, rebuilt in place when their settings change.
    let (tmdb_now, tmdb) = tokio::sync::watch::channel(None);
    let live = live::Live::start(
        live::Fixed {
            pool: pool.clone(),
            data_dir: config.data_dir.clone(),
            ffprobe: config.ffprobe.clone(),
            ffmpeg: config.ffmpeg.clone(),
            transcoder,
            ways_in: Arc::new(config.ways_in.clone()),
            tmdb: tmdb_now,
            stems_dir: config.stems.as_ref().map(|s| s.dir.clone()),
        },
        &config,
    )?;
    // What's known of whether each library answers, before anything reads one.
    library::health::load(&pool, &libraries).await?;
    tokio::spawn(library::health::run(pool.clone(), libraries.clone()));
    tokio::spawn(library::watch::run(pool.clone(), libraries.clone()));
    // What changed while Melete was down, once the first check says which libraries answer.
    tokio::spawn(library::changed::look(pool.clone(), libraries.clone()));
    spawn_background_jobs(&pool, &config, libraries, tmdb);
    start_tunnel(&pool, &config, &live).await?;

    tokio::spawn(acme::run(pool.clone(), config.data_dir.clone()));
    tls::start(&config, live.service()).await?;
    // Connection info gives sign-in lockouts and the ways in the caller's address.
    let app = live
        .service()
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    // A server that stops answering ends, so the container's restart policy starts it again.
    healthcheck::watch(config.bind);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Starts Melete's own WireGuard tunnel when its port is set, serving the API to its peers.
async fn start_tunnel(
    pool: &sqlx::SqlitePool,
    config: &config::Config,
    live: &Arc<live::Live>,
) -> anyhow::Result<()> {
    let Some(settings) = config.tunnel.clone() else {
        return Ok(());
    };
    let started = tunnel::Tunnel::start(pool, settings, live.service()).await?;
    tracing::info!(
        port = started.port().await,
        address = %started.own_address(),
        "Melete's own tunnel is listening"
    );
    live.tunnel().set(started);
    Ok(())
}

/// Runs `melete seedbox host-key <host> [port]` when that's the command, saying whether it was.
async fn show_seedbox_host_key(args: &[String]) -> anyhow::Result<bool> {
    // Needs no configuration but the proxy's: it's how the seedbox's key is found before it's
    // pinned.
    if let ["seedbox", "host-key", host, rest @ ..] = args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        let port = match rest {
            [] => 22,
            [port] => port
                .parse()
                .with_context(|| format!("{port:?} isn't a port"))?,
            _ => bail!("{}", cli::USAGE),
        };
        proxy::apply(cli::proxy_setup().await?);
        let key = seedbox::host_key(host, port).await?;
        println!("{host}:{port} presents the host key {key}");
        println!(
            "Check it with your download server's provider, then set MELETE_SEEDBOX_HOST_KEY={key}"
        );
        return Ok(true);
    }
    Ok(false)
}

/// Warns when there's no user yet, saying how to create the first one.
async fn warn_without_users(pool: &sqlx::SqlitePool) -> anyhow::Result<()> {
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await?;
    if users == 0 {
        tracing::warn!(
            "no users yet; create one with: docker exec melete melete user add <name> --admin"
        );
    }
    Ok(())
}

/// Checks the transcode folder is apart from the data and the libraries, then starts the
/// transcoder and its supervisor.
fn start_transcoder(config: &config::Config) -> anyhow::Result<Arc<transcode::Transcoder>> {
    let mut protected: Vec<&std::path::Path> = vec![&config.data_dir];
    protected.extend(config.libraries.iter().map(|l| l.path.as_path()));
    transcode::check_dir(&config.transcode_dir, &protected)?;
    let transcoder = transcode::Transcoder::new(
        config.ffmpeg.clone(),
        config.hwaccel,
        config.transcode_dir.clone(),
        config.max_transcodes,
    );
    transcoder.spawn_supervisor();
    transcoder.put_viewers_first();
    Ok(transcoder)
}

/// Says which ways in reach Melete, warning about ones that look like an untrusted proxy and
/// ones a trusted proxy opens the household's parts by.
fn log_ways_in(ways_in: &ways_in::WaysIn) {
    match &ways_in.ways {
        Some(ways) => {
            let names: Vec<&str> = ways.iter().map(|w| w.name.as_str()).collect();
            tracing::info!(ways = ?names, "only the ways in listed reach Melete");
            for way in ways {
                if let Some(max) = way.max_bitrate {
                    tracing::info!(
                        way = way.name,
                        max,
                        "video through this way is held to max bits per second"
                    );
                }
            }
            ways_in.warn_at_start();
        }
        None => tracing::info!("MELETE_WAYS_IN is not set; every address reaches everything"),
    }
}

/// Music split into its parts by the separator beside Melete, when it's set up.
fn start_stems(
    pool: &sqlx::SqlitePool,
    config: &config::Config,
    transcoder: &Arc<transcode::Transcoder>,
) {
    match &config.stems {
        Some(folders) => {
            tracing::info!("music is split into its parts by the stem separator");
            tokio::spawn(stems::work(
                pool.clone(),
                folders.clone(),
                transcoder.clone(),
            ));
        }
        None => tracing::info!(
            "music isn't split into parts; MELETE_STEMS_DIR and MELETE_STEMS_JOBS turn it on"
        ),
    }
}

/// Trailers downloaded by the trailer downloader beside Melete, when it's set up.
async fn start_trailers(
    pool: &sqlx::SqlitePool,
    config: &config::Config,
    transcoder: &Arc<transcode::Transcoder>,
) {
    let videos = trailers::videos_dir(&config.data_dir);
    if let Err(err) = trailers::remember_folder(pool, &videos).await {
        tracing::warn!(error = %err, "couldn't record where downloaded trailers are");
    }
    match &config.trailer_jobs {
        Some(jobs) => {
            tracing::info!("titles' trailers are downloaded by the trailer downloader");
            tokio::spawn(trailers::work(
                pool.clone(),
                trailers::Folders {
                    jobs: jobs.clone(),
                    videos,
                },
                transcoder.clone(),
                config.ffmpeg.clone(),
            ));
        }
        None => tracing::info!("no trailers are downloaded; MELETE_TRAILER_JOBS turns it on"),
    }
}

/// Motion covers are no longer made from still covers: the videos an earlier version made, in
/// its own folder under the config folder, go once. An album's own motion cover, in the
/// library, is never touched.
fn remove_made_motion_covers(data_dir: &std::path::Path) {
    let dir = data_dir.join("motion");
    if !dir.is_dir() {
        return;
    }
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => tracing::info!("removed the motion covers an earlier version made"),
        Err(err) => {
            tracing::warn!(error = %err, "couldn't remove the motion covers an earlier version made")
        }
    }
}

/// Starts the jobs that run beside the server: analysing music, working out works, the daily
/// backup, reading lyrics, finding segments, colouring covers, and the scans and other
/// housekeeping.
fn spawn_background_jobs(
    pool: &sqlx::SqlitePool,
    config: &config::Config,
    libraries: Vec<library::Library>,
    tmdb: tokio::sync::watch::Receiver<Option<Arc<tmdb::Client>>>,
) {
    tokio::spawn(background::analyse_music(
        pool.clone(),
        sound::Tools {
            ffmpeg: config.ffmpeg.clone(),
            ffprobe: config.ffprobe.clone(),
        },
    ));
    tokio::spawn(background::work_out_works(pool.clone()));
    tokio::spawn(background::match_on_request(pool.clone(), tmdb.clone()));
    tokio::spawn(background::refresh_series_between_scans(
        pool.clone(),
        tmdb.clone(),
    ));
    tokio::spawn(backup::daily(pool.clone(), config.data_dir.clone()));
    tokio::spawn(background::read_lyrics(pool.clone()));
    tokio::spawn(background::find_segments(
        pool.clone(),
        config.ffmpeg.clone(),
    ));
    tokio::spawn(background::colour_covers(
        pool.clone(),
        config.ffmpeg.clone(),
        config.data_dir.join("artwork").join("music"),
    ));
    tokio::spawn(background::housekeeping(
        pool.clone(),
        libraries,
        tmdb,
        config.ffprobe.clone(),
        config.data_dir.join("subtitles"),
        config.data_dir.join("artwork"),
        trickplay::folder(&config.data_dir),
    ));
    tokio::spawn(background::forget_pictures_when_over(
        pool.clone(),
        config.data_dir.join("artwork"),
    ));
    tokio::spawn(background::fetch_import_subtitles(
        pool.clone(),
        config.data_dir.join("subtitles"),
    ));
    tokio::spawn(background::make_trickplay(
        pool.clone(),
        config.ffmpeg.clone(),
        trickplay::folder(&config.data_dir),
    ));
}

/// Resolves on Ctrl+C or SIGTERM (what `docker stop` sends to PID 1).
async fn shutdown_signal() {
    // SIGTERM isn't one of the signals that can't be caught, and the runtime has signals on.
    let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM can always be caught");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    #[test]
    fn made_motion_covers_go_and_nothing_else() {
        let data = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(data.path().join("motion")).unwrap();
        std::fs::write(data.path().join("motion/3.mp4"), b"video").unwrap();
        std::fs::create_dir_all(data.path().join("artwork")).unwrap();
        std::fs::write(data.path().join("artwork/a.jpg"), b"art").unwrap();
        super::remove_made_motion_covers(data.path());
        assert!(!data.path().join("motion").exists());
        assert!(data.path().join("artwork/a.jpg").exists());
        // Gone already: nothing to do.
        super::remove_made_motion_covers(data.path());
    }
}
