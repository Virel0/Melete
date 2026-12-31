//! What's below its profile's cutoff in an area, and whether it still is when its turn comes:
//! a run for upgrades searches each such movie, and each such episode on its own, so every
//! result is judged against exactly the file it would replace. A season with several such
//! episodes is searched for first, as a pack judges each of its copies against the file it
//! would replace; what a pack it grabs holds is then on its way, and the rest searched for.

use std::collections::BTreeMap;

use super::*;

/// Every monitored movie, or monitored episode, whose file is below its profile's cutoff and
/// has nothing on its way, as the managed lists judge it. Albums aren't upgraded.
pub(super) async fn below_cutoff(pool: &SqlitePool, area: Area) -> anyhow::Result<Vec<Item>> {
    let mut items = Vec::new();
    match area {
        Area::Movies => {
            for title in crate::manage::movies(pool).await? {
                if let (Some(id), Some(true), None) =
                    (title.wanted_id, title.cutoff_unmet, &title.download)
                {
                    items.push(Item::Movie {
                        id,
                        title: title.title,
                    });
                }
            }
        }
        Area::Series => {
            for anime in [false, true] {
                for title in crate::manage::series(pool, anime).await? {
                    let Some(id) = title.wanted_id else { continue };
                    let mut seasons: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
                    for (season, episode) in title.detail.unmet_episodes {
                        seasons.entry(season).or_default().push(episode);
                    }
                    let mut whole = whole_show_upgraded(title.detail.episodes_on_disk, &seasons);
                    for (season, episodes) in seasons {
                        // The whole show is looked for first, in its first season's search.
                        if std::mem::take(&mut whole) {
                            items.push(Item::Show {
                                id,
                                title: title.title.clone(),
                                season,
                            });
                        } else if episodes.len() >= SEASON_FIRST {
                            items.push(Item::Season {
                                id,
                                title: title.title.clone(),
                                season,
                            });
                        }
                        items.extend(episodes.into_iter().map(|episode| Item::Episode {
                            id,
                            title: title.title.clone(),
                            season,
                            episode,
                        }));
                    }
                }
            }
        }
        Area::Albums | Area::Books | Area::Songs => {}
    }
    Ok(items)
}

/// Whether an item is still monitored, below its cutoff as its own search would judge the
/// file, and without a download on its way, since a sync may have grabbed it meanwhile.
pub(super) async fn still_below_cutoff(pool: &SqlitePool, item: &Item) -> anyhow::Result<bool> {
    let (target, monitored, under_way): (Target, bool, bool) = match item {
        Item::Movie { id, .. } => {
            let (monitored, under_way) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT w.monitored = 1, EXISTS (SELECT 1 FROM downloads d
                     WHERE d.wanted_movie_id = w.id AND d.state IN {UNDER_WAY})
                 FROM wanted_movies w WHERE w.id = ?"
            )))
            .bind(id)
            .fetch_optional(pool)
            .await?
            .unwrap_or((false, false));
            (Target::Movie(*id), monitored, under_way)
        }
        Item::Episode {
            id,
            season,
            episode,
            ..
        } => {
            let (monitored, under_way) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT w.monitored = 1
                        AND EXISTS (SELECT 1 FROM wanted_seasons s WHERE s.wanted_series_id = w.id
                                    AND s.season = ?2 AND s.monitored = 1)
                        AND NOT EXISTS (SELECT 1 FROM wanted_episode_overrides o
                                        WHERE o.wanted_series_id = w.id AND o.season = ?2
                                          AND o.episode = ?3 AND o.monitored = 0),
                        EXISTS (SELECT 1 FROM downloads d
                                WHERE d.wanted_series_id = w.id AND d.state IN {UNDER_WAY}
                                  AND (d.season IS NULL OR (d.season = ?2
                                       AND (d.episode IS NULL OR d.episode = ?3))
                                       OR EXISTS (SELECT 1 FROM json_each(d.seasons,
                                                      '$.\"' || ?2 || '\"') WHERE value = ?3)))
                 FROM wanted_series w WHERE w.id = ?1"
            )))
            .bind(id)
            .bind(season)
            .bind(episode)
            .fetch_optional(pool)
            .await?
            .unwrap_or((false, false));
            let target = Target::Series {
                id: *id,
                season: *season,
                episode: Some(*episode),
            };
            (target, monitored, under_way)
        }
        // Each of its episodes is judged on its own when its turn comes.
        Item::Season { id, season, .. } | Item::Show { id, season, .. } => {
            let (monitored, under_way): (bool, bool) =
                sqlx::query_as(sqlx::AssertSqlSafe(format!(
                    "SELECT w.monitored = 1
                            AND EXISTS (SELECT 1 FROM wanted_seasons s
                                        WHERE s.wanted_series_id = w.id AND s.season = ?2
                                          AND s.monitored = 1),
                            EXISTS (SELECT 1 FROM downloads d
                                    WHERE d.wanted_series_id = w.id AND d.state IN {UNDER_WAY}
                                      AND (d.season IS NULL
                                           OR (d.season = ?2 AND d.episode IS NULL)
                                           OR json_type(d.seasons, '$.\"' || ?2 || '\"')
                                              IS NOT NULL))
                     FROM wanted_series w WHERE w.id = ?1"
                )))
                .bind(id)
                .bind(season)
                .fetch_optional(pool)
                .await?
                .unwrap_or((false, false));
            return Ok(monitored && !under_way);
        }
        Item::Album { .. } | Item::Book { .. } | Item::Song { .. } => return Ok(false),
    };
    Ok(monitored && !under_way && search::cutoff_unmet(pool, target).await? == Some(true))
}

/// How many of a season's episodes below the cutoff have it searched for as a whole first.
const SEASON_FIRST: usize = 2;

/// Whether a show's upgrades are looked for as a pack of the whole show first: at least half
/// of its monitored episodes on disk (`on_disk`) are below the cutoff, in two seasons or more
/// (`unmet`, by season), as a run for what's missing judges a show mostly missing.
fn whole_show_upgraded(on_disk: i64, unmet: &BTreeMap<i64, Vec<i64>>) -> bool {
    let below: usize = unmet.values().map(Vec::len).sum();
    on_disk > 0 && unmet.len() >= 2 && below as i64 * 2 >= on_disk
}

/// The download states of one under way.
const UNDER_WAY: &str = crate::manage::UNDER_WAY;

#[cfg(test)]
mod tests {
    use super::super::tests::{admin, finished, sources};
    use super::*;
    use crate::config::Secret;
    use crate::deluge;
    use crate::downloads::Fetcher;
    use crate::rss::tests::{indexer, releases, setup, want_dune, want_frieren};

    /// A file in the library: in folder `folder` (a movie's or a series'), at `name`.
    async fn file(pool: &SqlitePool, folder: (&str, i64), name: &str, episode: Option<(i64, i64)>) {
        let (column, id) = folder;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO media_files (library_id, rel_path, size, modified_at, {column}, season,
                 episode, first_seen_generation, seen_generation) VALUES (1, ?, 1, 0, ?, ?, ?, 1, 1)"
        )))
        .bind(name)
        .bind(id)
        .bind(episode.map(|e| e.0))
        .bind(episode.map(|e| e.1))
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn searches_and_grabs_upgrades_for_movies_below_their_cutoff() {
        let pool = setup().await;
        let who = admin(&pool).await;
        let dune = want_dune(&pool).await;
        // Dune's file is a 1080p web release, below 4K Preferred's cutoff; Arrival's reaches it.
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (5, 1, 'Dune', 'Dune', 1), (6, 1, 'Arrival', 'Arrival', 1);
             UPDATE wanted_movies SET movie_id = 5;
             INSERT INTO wanted_movies (tmdb_id, title, year, monitored, source, added_at,
                     quality_profile, movie_id)
                 VALUES (329865, 'Arrival', 2016, 1, 'radarr', 0, '4K Preferred', 6);",
        )
        .execute(&pool)
        .await
        .unwrap();
        file(
            &pool,
            ("movie_id", 5),
            "Dune/Dune.Part.Two.2024.1080p.WEB-DL.mkv",
            None,
        )
        .await;
        let arrival = "Arrival/Arrival.2016.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.7.1.mkv";
        file(&pool, ("movie_id", 6), arrival, None).await;
        let feed = indexer(&pool, "[2000]").await;
        feed.lock().unwrap().0 = releases(&[(
            "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR",
            "",
        )]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });
        let start = |pipeline| {
            start_for(
                &pool,
                sources(Some(pipeline)),
                Area::Movies,
                Goal::CutoffUnmet,
                who,
            )
        };

        let run = start(pipeline.clone()).await.unwrap().unwrap();
        assert_eq!(run.goal, "cutoff_unmet");
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.total, run.searched, run.grabbed),
            ("done", 1, 1, 1),
            "{run:?}"
        );
        let searched: Vec<i64> = sqlx::query_scalar("SELECT wanted_movie_id FROM searches")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(searched, [dune], "Arrival reaches its cutoff");

        // The upgrade is on its way now, so a second run has nothing to do.
        let run = start(pipeline).await.unwrap().unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!((run.total, run.searched), (0, 0), "{run:?}");
    }

    #[tokio::test]
    async fn searches_each_monitored_episode_below_its_cutoff_on_its_own() {
        let pool = setup().await;
        let who = admin(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (3, 1, 'Frieren', 'Frieren', 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        // Season 1 is monitored but for episode 7; season 2 isn't.
        let frieren = want_frieren(&pool, Some(3)).await;
        let folder = ("series_id", 3);
        file(
            &pool,
            folder,
            "Frieren/Frieren.S01E01.1080p.WEB-DL.mkv",
            Some((1, 1)),
        )
        .await;
        let remux = "Frieren/Frieren.S01E02.2160p.BluRay.REMUX.DV.HDR10.TrueHD.7.1.mkv";
        file(&pool, folder, remux, Some((1, 2))).await;
        file(
            &pool,
            folder,
            "Frieren/Frieren.S01E07.720p.HDTV.mkv",
            Some((1, 7)),
        )
        .await;
        file(
            &pool,
            folder,
            "Frieren/Frieren.S02E01.720p.HDTV.mkv",
            Some((2, 1)),
        )
        .await;
        let feed = indexer(&pool, "[5000]").await;
        feed.lock().unwrap().0 = releases(&[]);

        let run = start_for(&pool, sources(None), Area::Series, Goal::CutoffUnmet, who)
            .await
            .unwrap()
            .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.total, run.searched),
            ("done", 1, 1),
            "{run:?}"
        );
        let searched: Vec<(i64, i64, Option<i64>)> =
            sqlx::query_as("SELECT wanted_series_id, season, episode FROM searches")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(searched, [(frieren, 1, Some(1))]);
    }

    #[tokio::test]
    async fn an_upgrade_numbered_from_the_first_episode_replaces_only_its_episode() {
        let pool = setup().await;
        let who = admin(&pool).await;
        crate::episode_order::testing::some_anime_in_seasons(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', '/a');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                     match_tmdb_id)
                 VALUES (3, 1, 'Some Anime', 'Some Anime', 1, 100);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type,
                     quality_profile, source, added_at, series_id, original_language)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', '4K Preferred', 'sonarr', 0, 3,
                     'en');
             INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, 2, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        // S02E06 is below the cutoff; S02E07, beside it, reaches it.
        let folder = ("series_id", 3);
        let six = "Some Anime/Some.Anime.S02E06.720p.HDTV.x264-GRP.mkv";
        file(&pool, folder, six, Some((2, 6))).await;
        let seven = "Some Anime/Some.Anime.S02E07.2160p.BluRay.REMUX.HEVC-GRP.mkv";
        file(&pool, folder, seven, Some((2, 7))).await;
        let feed = indexer(&pool, "[5000]").await;
        // The 30th episode is the group's S02E06.
        let thirty = "[SubsPlease] Some Anime - 30 (1080p) [ABCD1234].mkv";
        feed.lock().unwrap().0 = releases(&[(thirty, "")]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start_for(
            &pool,
            sources(Some(pipeline)),
            Area::Series,
            Goal::CutoffUnmet,
            who,
        )
        .await
        .unwrap()
        .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.total, run.searched, run.grabbed),
            ("done", 1, 1, 1),
            "{run:?}"
        );
        let (title, episode, replaces): (String, Option<i64>, String) =
            sqlx::query_as("SELECT title, episode, replaces FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((title.as_str(), episode), (thirty, Some(6)));
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        let replaced: Vec<&str> = replaces.iter().map(|r| r.rel_path.as_str()).collect();
        assert_eq!(replaced, [six]);
    }

    #[tokio::test]
    async fn a_season_with_several_episodes_below_the_cutoff_takes_a_pack_first() {
        let pool = setup().await;
        let who = admin(&pool).await;
        crate::episode_order::testing::some_anime_in_seasons(&pool).await;
        sqlx::raw_sql(
            "UPDATE tmdb_episodes SET air_date = '2020-01-01' WHERE series_tmdb_id = 100;
             INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', '/a');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                     match_tmdb_id)
                 VALUES (3, 1, 'Some Anime', 'Some Anime', 1, 100);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type,
                     quality_profile, source, added_at, series_id, original_language)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', '4K Preferred', 'sonarr', 0, 3,
                     'en');
             INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, 2, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        // S02E05 and S02E06 are below the cutoff; S02E07 reaches it.
        let folder = ("series_id", 3);
        let five = "Some Anime/Some.Anime.S02E05.720p.HDTV.x264-GRP.mkv";
        let six = "Some Anime/Some.Anime.S02E06.720p.HDTV.x264-GRP.mkv";
        let seven = "Some Anime/Some.Anime.S02E07.2160p.BluRay.REMUX.HEVC-GRP.mkv";
        for (name, episode) in [(five, 5), (six, 6), (seven, 7)] {
            file(&pool, folder, name, Some((2, episode))).await;
        }
        let feed = indexer(&pool, "[5000]").await;
        let pack = "Some.Anime.S02.1080p.BluRay.x264-GRP";
        feed.lock().unwrap().0 = releases(&[(pack, "")]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start_for(
            &pool,
            sources(Some(pipeline)),
            Area::Series,
            Goal::CutoffUnmet,
            who,
        )
        .await
        .unwrap()
        .unwrap();
        let run = finished(&pool, run.id).await;
        // The season, then its two episodes: on their way in the pack, so not searched for.
        assert_eq!(
            (run.state.as_str(), run.total, run.searched, run.grabbed),
            ("done", 3, 1, 1),
            "{run:?}"
        );
        let searched: Vec<(i64, Option<i64>)> =
            sqlx::query_as("SELECT season, episode FROM searches")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(searched, [(2, None)]);
        let (title, replaces): (String, String) =
            sqlx::query_as("SELECT title, replaces FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(title, pack);
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        let mut replaced: Vec<&str> = replaces.iter().map(|r| r.rel_path.as_str()).collect();
        replaced.sort_unstable();
        assert_eq!(replaced, [five, six]);
    }

    /// Probes the library file at `name` as having audio tracks in `languages` (null for one
    /// whose language isn't tagged).
    pub(crate) async fn probed(pool: &SqlitePool, name: &str, languages: &[Option<&str>]) {
        let audio: Vec<serde_json::Value> = languages
            .iter()
            .enumerate()
            .map(|(index, language)| {
                serde_json::json!({ "index": index + 1, "codec": "aac", "profile": null,
                    "channels": 2, "channel_layout": null, "language": language, "title": null,
                    "default": index == 0 })
            })
            .collect();
        let info = serde_json::json!({ "container": "matroska,webm", "duration_seconds": 1400.0,
            "bit_rate": null, "video": [], "audio": audio, "subtitles": [] });
        sqlx::query(
            "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
             SELECT id, size, modified_at, 1, ? FROM media_files WHERE rel_path = ?",
        )
        .bind(info.to_string())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_show_with_its_own_audio_upgrades_only_files_known_to_lack_it() {
        let pool = setup().await;
        let who = admin(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (3, 1, 'Frieren', 'Frieren', 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let frieren = want_frieren(&pool, Some(3)).await;
        sqlx::query(
            "UPDATE wanted_series SET original_language = 'ja', audio_language = 'en' WHERE id = ?",
        )
        .bind(frieren)
        .execute(&pool)
        .await
        .unwrap();
        // Three 4K remuxes, at the profile's cutoff, whose names don't say their audio: only
        // episode 1's is known to lack English. Episode 2's has it; episode 3's isn't tagged.
        let folder = ("series_id", 3);
        let remux = |e: i64| format!("Frieren/Frieren.S01E0{e}.2160p.BluRay.REMUX.HEVC-GRP.mkv");
        for e in 1..=3 {
            file(&pool, folder, &remux(e), Some((1, e))).await;
        }
        probed(&pool, &remux(1), &[Some("jpn")]).await;
        probed(&pool, &remux(2), &[Some("jpn"), Some("eng")]).await;
        probed(&pool, &remux(3), &[Some("jpn"), None]).await;
        let feed = indexer(&pool, "[5000]").await;
        // Only the dual-audio one counts as English: the other is taken to be Japanese.
        let dual = "Frieren.Beyond.Journeys.End.S01E01.1080p.BluRay.Dual.Audio.x264-GRP";
        let plain = "Frieren.Beyond.Journeys.End.S01E01.1080p.BluRay.x264-OTHER";
        feed.lock().unwrap().0 = releases(&[(plain, ""), (dual, "")]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start_for(
            &pool,
            sources(Some(pipeline)),
            Area::Series,
            Goal::CutoffUnmet,
            who,
        )
        .await
        .unwrap()
        .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.total, run.searched, run.grabbed),
            ("done", 1, 1, 1),
            "{run:?}"
        );
        let searched: Vec<(i64, Option<i64>)> =
            sqlx::query_as("SELECT season, episode FROM searches")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(searched, [(1, Some(1))]);
        let (title, replaces): (String, String) =
            sqlx::query_as("SELECT title, replaces FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(title, dual);
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        let replaced: Vec<&str> = replaces.iter().map(|r| r.rel_path.as_str()).collect();
        assert_eq!(replaced, [remux(1)]);
    }

    #[test]
    fn a_show_mostly_below_its_cutoff_in_two_seasons_is_upgraded_whole_first() {
        let unmet = |seasons: &[(i64, usize)]| -> BTreeMap<i64, Vec<i64>> {
            seasons
                .iter()
                .map(|(season, n)| (*season, (1..=*n as i64).collect()))
                .collect()
        };
        assert!(whole_show_upgraded(40, &unmet(&[(1, 10), (2, 10)])));
        assert!(
            !whole_show_upgraded(40, &unmet(&[(1, 10), (2, 9)])),
            "under half"
        );
        assert!(!whole_show_upgraded(20, &unmet(&[(1, 20)])), "one season");
        assert!(!whole_show_upgraded(0, &unmet(&[])));
    }

    #[tokio::test]
    async fn a_show_mostly_below_its_cutoff_is_searched_for_whole_first() {
        let pool = setup().await;
        let who = admin(&pool).await;
        crate::episode_order::testing::some_anime_in_seasons(&pool).await;
        sqlx::raw_sql(
            "UPDATE tmdb_episodes SET air_date = '2020-01-01' WHERE series_tmdb_id = 100;
             INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', '/a');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                     match_tmdb_id)
                 VALUES (3, 1, 'Some Anime', 'Some Anime', 1, 100);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type,
                     quality_profile, source, added_at, series_id, original_language)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', '4K Preferred', 'sonarr', 0, 3,
                     'en');
             INSERT INTO wanted_seasons (wanted_series_id, season, monitored)
                 VALUES (1, 1, 1), (1, 2, 1), (1, 3, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        // Every episode on disk, below the cutoff.
        let folder = ("series_id", 3);
        for (season, episodes) in [(1, 24), (2, 23), (3, 12)] {
            for e in 1..=episodes {
                let name =
                    format!("Some Anime/Some.Anime.S{season:02}E{e:02}.720p.HDTV.x264-GRP.mkv");
                file(&pool, folder, &name, Some((season, e))).await;
            }
        }
        let feed = indexer(&pool, "[5000]").await;
        let batch = "[Group] Some Anime (01-59+Movies+Specials) [BD+CR] [1080p][Batch]";
        // A pack of season 1 alone ranks as well, and would be its season's pick.
        let season = "[Group] Some Anime S01 [BD 1080p]";
        feed.lock().unwrap().0 = releases(&[(season, ""), (batch, "")]);
        let (url, _fake) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });

        let run = start_for(
            &pool,
            sources(Some(pipeline)),
            Area::Series,
            Goal::CutoffUnmet,
            who,
        )
        .await
        .unwrap()
        .unwrap();
        let run = finished(&pool, run.id).await;
        assert_eq!(
            (run.state.as_str(), run.searched, run.grabbed),
            ("done", 1, 1),
            "{run:?}"
        );
        // One search, season 1's, and the batch from it, which upgrades every season, though
        // season 1's own pack ranks as well: the others and their episodes have it on its way.
        let searched: Vec<(i64, Option<i64>)> =
            sqlx::query_as("SELECT season, episode FROM searches")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(searched, [(1, None)]);
        let (title, replaces): (String, String) =
            sqlx::query_as("SELECT title, replaces FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(title, batch);
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        assert_eq!(replaces.len(), 59);
    }
}
