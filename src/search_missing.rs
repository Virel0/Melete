//! Searching for everything missing in an area at once, as the *arrs' "Search all
//! missing" does: every monitored wanted movie that isn't in a library or on its way, every
//! monitored season of a monitored series still missing episodes, or every monitored album of a
//! monitored artist that isn't on disk or downloading. Each is searched as its own search would
//! be (indexers, and Soulseek for albums) and, when downloads are on, the best accepted result
//! is grabbed, as an RSS sync or an approved request does. A season whose search grabbed
//! nothing (no pack holds its missing episodes yet) has each missing episode searched for next
//! on its own. Wanted songs are searched for on Soulseek alone, and the run stops when slskd is
//! away or signed out, since every song after would go unanswered too.
//!
//! Pacing: a run makes one search at a time, and starts the next no sooner than [`PACE`] after
//! the last one ended, so each indexer is asked at most once per pace from a run. Indexers
//! have no limits recorded in Melete, so this is the run's own ceiling; when an indexer answers
//! that it has reached its limit, the rest of the run leaves it out, and the run stops only when
//! every indexer has (an album search still asks Soulseek). One run at a
//! time per area (the database's own constraint); it can be asked to stop, and finishes the
//! search under way first.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::unix_now;
use crate::downloads::Pipeline;
use crate::progress::{self, Step};
use crate::rss::Grabbed;
use crate::search::{self, IndexerOutcome, Refused, Target};
use crate::{album_search, artist_search, book_search, slskd, tmdb, torznab};

mod control;
mod finding;
mod records;
mod running;
mod upgrades;

pub use control::*;
use finding::*;
pub use records::*;
pub(crate) use running::*;
use upgrades::*;

/// The least time from the end of one search in a run to the start of the next.
pub const PACE: Duration = Duration::from_secs(15);

/// Notes kept on a run at most; the rest are counted.
const NOTES_KEPT: usize = 50;

/// What a run needs from outside.
#[derive(Clone)]
pub struct Sources {
    /// TMDB, for movie and series details; None when it isn't set up.
    pub tmdb: Option<Arc<tmdb::Client>>,
    /// slskd, so album searches also ask Soulseek; None when it isn't set up.
    pub slskd: Option<Arc<slskd::Client>>,
    /// Deluge, for torrents; None when downloads are off.
    pub pipeline: Option<Arc<Pipeline>>,
    /// [`PACE`], but none in tests.
    pub pace: Duration,
}

/// Which kind of wanted title a run searches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Movies,
    Series,
    Albums,
    /// Wanted books, audiobooks and comics.
    Books,
    /// Wanted songs, on Soulseek.
    Songs,
}

impl Area {
    /// The area named "movies", "series", "albums" or "books"; `None` for any other text, and for
    /// songs, whose runs have a request of their own.
    pub fn parse(text: &str) -> Option<Area> {
        match text {
            "movies" => Some(Area::Movies),
            "series" => Some(Area::Series),
            "albums" => Some(Area::Albums),
            "books" => Some(Area::Books),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Area::Movies => "movies",
            Area::Series => "series",
            Area::Albums => "albums",
            Area::Books => "books",
            Area::Songs => "songs",
        }
    }
}

/// What a run searches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// What's missing.
    Missing,
    /// Upgrades of files below their profile's cutoff: movies and episodes, each on its own.
    CutoffUnmet,
}

impl Goal {
    fn as_str(self) -> &'static str {
        match self {
            Goal::Missing => "missing",
            Goal::CutoffUnmet => "cutoff_unmet",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Secret;
    use crate::db;
    use crate::deluge;
    use crate::downloads::Fetcher;
    use crate::rss::tests::{indexer, releases, setup, want_dune, want_frieren};

    pub(super) async fn admin(pool: &SqlitePool) -> i64 {
        crate::auth::testing::user(pool, "admin", true).await.id
    }

    pub(super) fn sources(pipeline: Option<Arc<Pipeline>>) -> Sources {
        Sources {
            tmdb: None,
            slskd: None,
            pipeline,
            pace: Duration::ZERO,
        }
    }

    pub(super) async fn finished(pool: &SqlitePool, id: i64) -> MissingSearch {
        for _ in 0..500 {
            let run = get(pool, id).await.unwrap().unwrap();
            if !matches!(run.state.as_str(), "running" | "stopping") {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("missing search {id} didn't finish");
    }

    #[test]
    fn knows_an_indexer_at_its_limit() {
        for limited in [
            torznab::Error::Status(429).to_string(),
            torznab::Error::Indexer {
                code: "500".into(),
                description: "Request limit reached".into(),
            }
            .to_string(),
        ] {
            assert!(says_limit(&limited), "{limited}");
        }
        for other in [
            torznab::Error::Status(500).to_string(),
            torznab::Error::Rejected.to_string(),
            torznab::Error::Indexer {
                code: "201".into(),
                description: "Incorrect parameter".into(),
            }
            .to_string(),
        ] {
            assert!(!says_limit(&other), "{other}");
        }
    }

    #[tokio::test]
    async fn searches_every_missing_movie_once_and_grabs_the_best() {
        let pool = setup().await;
        let who = admin(&pool).await;
        let dune = want_dune(&pool).await;
        // Arrival is in a library, Alien isn't monitored, and Heat's download is on its way.
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (5, 1, 'Arrival (2016)', 'Arrival', 1);
             INSERT INTO media_files (library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, movie_id)
                 VALUES (1, 'Arrival (2016)/Arrival.mkv', 1, 0, 1, 1, 5);
             INSERT INTO wanted_movies (tmdb_id, title, year, monitored, source, added_at,
                     quality_profile, movie_id) VALUES
                 (329865, 'Arrival', 2016, 1, 'radarr', 0, '4K Preferred', 5),
                 (348, 'Alien', 1979, 0, 'radarr', 0, '4K Preferred', NULL),
                 (949, 'Heat', 1995, 1, 'radarr', 0, '4K Preferred', NULL);
             INSERT INTO downloads (infohash, title, wanted_movie_id, decision, state,
                     added_at, updated_at)
                 SELECT 'a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Heat', id, '{}',
                     'downloading', 0, 0 FROM wanted_movies WHERE tmdb_id = 949;",
        )
        .execute(&pool)
        .await
        .unwrap();
        let feed = indexer(&pool, "[2000]").await;
        feed.lock().unwrap().0 = releases(&[
            ("Dune.Part.Two.2024.1080p.WEB-DL.DDP5.1.H.264-FLUX", ""),
            (
                "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR",
                "",
            ),
        ]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start(&pool, sources(Some(pipeline.clone())), Area::Movies, who)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(run.state, "running");
        assert_eq!(run.started_by.as_deref(), Some("admin"));
        let run = finished(&pool, run.id).await;
        assert_eq!(run.state, "done", "{run:?}");
        assert_eq!(
            (run.total, run.done, run.searched, run.grabbed),
            (1, 1, 1, 1),
            "{run:?}"
        );
        let searched: Vec<i64> =
            sqlx::query_scalar("SELECT wanted_movie_id FROM searches ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            searched,
            [dune],
            "only Dune was missing with nothing on its way"
        );
        let grabbed: Vec<String> =
            sqlx::query_scalar("SELECT title FROM downloads WHERE wanted_movie_id = ?")
                .bind(dune)
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            grabbed,
            ["Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR"]
        );

        // Dune is on its way now, so a second run finds nothing missing.
        let run = start(&pool, sources(Some(pipeline)), Area::Movies, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!((run.total, run.searched), (0, 0));
        assert_eq!(latest(&pool).await.unwrap(), [run]);
    }

    #[tokio::test]
    async fn searches_each_missing_season_of_a_series() {
        let pool = setup().await;
        let who = admin(&pool).await;
        // Season 1 monitored, season 2 not: only season 1 is searched for.
        let frieren = want_frieren(&pool, None).await;
        let feed = indexer(&pool, "[5000]").await;
        feed.lock().unwrap().0 = releases(&[]);
        let run = start(&pool, sources(None), Area::Series, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.total, run.searched),
            ("done", 1, 1)
        );
        assert!(run.notes[0].starts_with("downloads are off"), "{run:?}");
        let searched: Vec<(i64, i64)> =
            sqlx::query_as("SELECT wanted_series_id, season FROM searches")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(searched, [(frieren, 1)]);
    }

    #[tokio::test]
    async fn a_pack_for_a_season_partly_on_disk_is_taken_for_what_it_adds() {
        let pool = setup().await;
        let who = admin(&pool).await;
        crate::episode_order::testing::some_anime_in_seasons(&pool).await;
        sqlx::raw_sql(
            "UPDATE tmdb_episodes SET air_date = '2020-01-01' WHERE series_tmdb_id = 100;
             INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', '/a');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                     match_tmdb_id)
                 VALUES (3, 1, 'Some Anime', 'Some Anime', 1, 100);
             INSERT INTO media_files (library_id, rel_path, size, modified_at, series_id, season,
                     episode, first_seen_generation, seen_generation)
                 VALUES (1, 'Some Anime/Some.Anime.S02E05.720p.HDTV.x264-GRP.mkv', 1, 0, 3, 2, 5,
                         1, 1),
                        (1, 'Some Anime/Some.Anime.S02E06.2160p.BluRay.REMUX.HEVC-GRP.mkv', 1, 0,
                         3, 2, 6, 1, 1);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type,
                     quality_profile, source, added_at, series_id, original_language)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', '4K Preferred', 'sonarr', 0, 3,
                     'en');
             INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, 2, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        // Season 2's 23 episodes are missing but for the fifth, a 720p file the pack is better
        // than, and the sixth, a remux better than the pack.
        let feed = indexer(&pool, "[5000]").await;
        feed.lock().unwrap().0 = releases(&[("Some.Anime.S02.1080p.BluRay.x264-GRP", "")]);
        let (url, fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });
        let run = start(&pool, sources(Some(pipeline)), Area::Series, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.searched, run.grabbed),
            ("done", 1, 1),
            "{run:?}"
        );
        assert_eq!(
            run.notes,
            [
                "Some Anime, season 2: took episodes 1–5, 7–23 from a pack (5 replacing \
                 the file on disk); kept 6 on disk"
            ]
        );
        assert_eq!(fake.lock().unwrap().torrents.len(), 1);
        let (episodes, replaces): (String, String) =
            sqlx::query_as("SELECT episodes, replaces FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
        let episodes: Vec<i64> = serde_json::from_str(&episodes).unwrap();
        let expected: Vec<i64> = (1..=23).filter(|e| *e != 6).collect();
        assert_eq!(episodes, expected);
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        let replaced: Vec<&str> = replaces.iter().map(|r| r.rel_path.as_str()).collect();
        assert_eq!(
            replaced,
            ["Some Anime/Some.Anime.S02E05.720p.HDTV.x264-GRP.mkv"]
        );
    }

    #[tokio::test]
    async fn searches_monitored_albums_not_on_disk_or_on_their_way() {
        let pool = db::open_in_memory().await;
        let who = admin(&pool).await;
        // OK Computer is missing; Kid A is downloading; Amnesiac isn't monitored; Hail to the
        // Thief is by an artist who isn't monitored.
        sqlx::query(
            "INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
                 VALUES (1, 'mb-1', 'Radiohead', 1, 'none', 'lidarr', 0),
                        (2, 'mb-2', 'Atoms', 0, 'none', 'lidarr', 0);
             INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at) VALUES
                 (7, 1, 'rg-ok', 'OK Computer', 1, 'lidarr', 0),
                 (8, 1, 'rg-kid', 'Kid A', 1, 'lidarr', 0),
                 (9, 1, 'rg-am', 'Amnesiac', 0, 'lidarr', 0),
                 (10, 2, 'rg-ht', 'Hail to the Thief', 1, 'lidarr', 0);
             INSERT INTO downloads (infohash, title, wanted_album_id, decision, state, added_at, updated_at)
                 VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Kid A', 8, '{}', 'downloading', 0, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let run = start(&pool, sources(None), Area::Albums, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!((run.state.as_str(), run.total, run.done), ("done", 1, 1));
        // The artist has no music profile, so it couldn't be searched for; the run says why.
        assert!(
            run.notes
                .iter()
                .any(|n| n.starts_with("OK Computer by Radiohead: ")),
            "{run:?}"
        );
    }

    #[tokio::test]
    async fn searches_soulseek_for_every_missing_song_and_stops_when_slskd_is_away() {
        let pool = setup().await;
        let who = admin(&pool).await;
        let preset = crate::music_profiles::lossless(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'music', 'music', '/music');
             INSERT INTO wanted_songs (id, title, artist, library_id, music_profile_id, source,
                     added_at) VALUES
                 (2, 'Paranoid Android', 'Radiohead', 3, ?1, 'manual', 1),
                 (4, 'Airbag', 'Radiohead', 3, ?1, 'manual', 2),
                 (5, 'Lucky', 'Radiohead', 3, ?1, 'manual', 3);
             -- Given up on by the hourly searches: this one asks again all the same.
             INSERT INTO soulseek_again (wanted_song_id, times, last_at) VALUES (2, 3, 0);
             INSERT INTO downloads (source, soulseek, title, wanted_song_id, decision, state,
                     added_at, updated_at)
                 VALUES ('soulseek', '{}', 'x', 5, '{}', 'downloading', 0, 0);",
        )
        .bind(preset)
        .execute(&pool)
        .await
        .unwrap();
        let answers = serde_json::json!([{"username": "bob", "hasFreeUploadSlot": true, "files": [{
            "filename": "@@bob\\Radiohead\\OK Computer\\02 Paranoid Android.flac",
            "size": 10, "bitDepth": 16,
        }]}]);
        let (slskd, seen) = slskd::testing::start(answers, 1).await;
        let music = Sources {
            slskd: Some(Arc::new(slskd)),
            ..sources(None)
        };
        seen.lock().unwrap().signed_out = true;
        let run = start(&pool, music.clone(), Area::Songs, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!((run.state.as_str(), run.searched), ("stopped", 0));
        assert!(
            run.message.as_deref().unwrap().contains("isn't signed in"),
            "{run:?}"
        );

        seen.lock().unwrap().signed_out = false;
        let run = start(&pool, music, Area::Songs, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.area.as_str(), run.state.as_str(), run.total),
            ("songs", "done", 2),
            "{run:?}"
        );
        assert_eq!((run.searched, run.grabbed), (2, 1), "{run:?}");
        assert_eq!(
            seen.lock().unwrap().texts,
            ["Radiohead Airbag", "Radiohead Paranoid Android"]
        );

        // Without slskd there's nowhere to ask.
        let run = start(&pool, sources(None), Area::Songs, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert!(run.message.unwrap().contains("slskd isn't set up"));
    }

    #[tokio::test]
    async fn searches_missing_books_and_comics_and_grabs_the_best_of_each() {
        let pool = db::open_in_memory().await;
        let who = admin(&pool).await;
        // Dune and every volume of Berserk are missing; Emma is on its way.
        sqlx::raw_sql(
            "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at) VALUES
                 (4, 'book', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 0),
                 (5, 'book', 'Emma', 'Jane Austen', 'name:jane austen␟emma', 1, 0);
             INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
                 added_at) VALUES (7, 'Berserk', 'berserk', 1, 1, 'all', 1, 0);
             INSERT INTO downloads (infohash, title, wanted_book_id, decision, state, added_at,
                 updated_at)
             VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Jane Austen - Emma EPUB', 5,
                 '{}', 'downloading', 0, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let feed = indexer(&pool, "[7000,7020,7030]").await;
        feed.lock().unwrap().0 = releases(&[
            ("Frank Herbert - Dune (1965) EPUB", ""),
            ("Berserk v02 (2003) (Digital) CBZ", ""),
        ]);
        let (url, fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start(&pool, sources(Some(pipeline)), Area::Books, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;

        assert_eq!(
            (run.state.as_str(), run.total, run.searched, run.grabbed),
            ("done", 2, 2, 2),
            "{run:?}"
        );
        assert_eq!(run.area, "books");
        // Each searched in its kind's categories, and the release naming it grabbed for it.
        let asked = feed.lock().unwrap().1.clone();
        assert!(asked[0].contains("cat=7000%2C7020"), "{asked:?}");
        assert!(asked[1].contains("cat=7030"), "{asked:?}");
        let grabbed: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT title, wanted_book_id, wanted_comic_id FROM downloads
             WHERE wanted_book_id IS NOT 5 ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            grabbed,
            [
                ("Frank Herbert - Dune (1965) EPUB".to_owned(), Some(4), None),
                ("Berserk v02 (2003) (Digital) CBZ".to_owned(), None, Some(7)),
            ]
        );
        assert_eq!(fake.lock().unwrap().torrents.len(), 2);
    }

    #[tokio::test]
    async fn only_one_run_at_a_time_in_an_area_and_it_can_be_stopped() {
        let pool = setup().await;
        let who = admin(&pool).await;
        for id in 1..=3 {
            sqlx::query(
                "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at,
                     quality_profile) VALUES (?, ?, ?, 1, 'radarr', 0, '4K Preferred')",
            )
            .bind(id)
            .bind(id)
            .bind(format!("Title {id}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let feed = indexer(&pool, "[2000]").await;
        feed.lock().unwrap().0 = releases(&[]);
        // A long pace, so the run waits between searches and can be stopped there.
        let slow = Sources {
            pace: Duration::from_secs(60),
            ..sources(None)
        };
        let run = start(&pool, slow.clone(), Area::Movies, who)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            start(&pool, slow.clone(), Area::Movies, who).await.unwrap(),
            Err(Already(run.id))
        );
        // Series can run beside it.
        let series = start(&pool, sources(None), Area::Series, who)
            .await
            .unwrap()
            .unwrap();
        // Wait for the first search, then stop during the pause before the second.
        for _ in 0..500 {
            if get(&pool, run.id).await.unwrap().unwrap().searched == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let stopping = stop(&pool, run.id).await.unwrap().unwrap();
        assert_eq!(stopping.state, "stopping");
        let run = finished(&pool, run.id).await;
        assert_eq!(run.state, "stopped");
        assert_eq!((run.total, run.searched), (3, 1));
        assert!(run.message.unwrap().starts_with("asked to stop"));
        assert_eq!(
            stop(&pool, run.id).await.unwrap(),
            Err(NotStopped::Finished)
        );
        assert_eq!(stop(&pool, 999).await.unwrap(), Err(NotStopped::NotFound));
        assert_eq!(finished(&pool, series.id).await.state, "done");

        // Free again once it's over.
        let next = start(&pool, sources(None), Area::Movies, who)
            .await
            .unwrap();
        assert!(next.is_ok());
    }

    #[tokio::test]
    async fn an_indexer_at_its_limit_stops_the_run() {
        let pool = setup().await;
        let who = admin(&pool).await;
        sqlx::query(
            "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at,
                 quality_profile) VALUES (1, 1, 'One', 1, 'radarr', 0, '4K Preferred'),
                                         (2, 2, 'Two', 1, 'radarr', 0, '4K Preferred')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let feed = indexer(&pool, "[2000]").await;
        feed.lock().unwrap().0 =
            r#"<?xml version="1.0"?><error code="500" description="Request limit reached"/>"#
                .into();
        let run = start(&pool, sources(None), Area::Movies, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(run.state, "stopped");
        assert_eq!(run.searched, 1, "the second title isn't searched");
        assert!(run.message.unwrap().contains("reached its limit"));
    }

    #[tokio::test]
    async fn an_indexer_at_its_limit_is_left_out_and_the_rest_carry_on() {
        let pool = setup().await;
        let who = admin(&pool).await;
        sqlx::query(
            "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at,
                 quality_profile) VALUES (1, 1, 'One', 1, 'radarr', 0, '4K Preferred'),
                                         (2, 2, 'Two', 1, 'radarr', 0, '4K Preferred')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let limited = indexer(&pool, "[2000]").await;
        limited.lock().unwrap().0 =
            r#"<?xml version="1.0"?><error code="500" description="Request limit reached"/>"#
                .into();
        let second = indexer(&pool, "[2000]").await;
        let run = start(&pool, sources(None), Area::Movies, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(run.state, "done", "{:?}", run.message);
        assert_eq!(run.searched, 2, "both titles are searched");
        assert!(
            run.notes.iter().any(|n| n.contains("reached its limit")),
            "{:?}",
            run.notes
        );
        // The one at its limit was asked once; the other, for both titles.
        assert_eq!(limited.lock().unwrap().1.len(), 1);
        assert_eq!(second.lock().unwrap().1.len(), 2);
    }

    #[tokio::test]
    async fn a_restart_ends_runs_it_cut_off() {
        let pool = db::open_in_memory().await;
        sqlx::query(
            "INSERT INTO missing_searches (area, state, started_at) VALUES ('albums', 'running', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        recover(&pool).await.unwrap();
        let run = get(&pool, 1).await.unwrap().unwrap();
        assert_eq!(run.state, "failed");
        assert!(run.finished_at.is_some());
    }
}
