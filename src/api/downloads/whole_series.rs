//! Replacing a whole series with one pack a season's search found: the complete series, or a
//! batch numbering every episode TMDB lists. First what it would take and replace, then, when an
//! admin chooses it, grabbing it so: every episode it holds of each monitored season, each file
//! on disk replaced whatever the profile says. A replaced file goes to its library's trash for 30
//! days only once the whole pack is in and its successor is in place (`upgrades::retire`); a
//! file holding several episodes, or outside the series' own folder, stays. Nothing does this by
//! itself.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Serialize;
use sqlx::SqlitePool;

use super::{ApiError, DownloadState, refused};
use crate::downloads::{self, Download};
use crate::release::Episodes;
use crate::rss::Part;
use crate::search::{self, Target};

/// One season, as replacing the whole series would take it.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub(super) struct SeasonPart {
    season: i64,
    /// The episodes brought home from the pack.
    episodes: Vec<i64>,
    /// How many files on disk they replace.
    replaces: usize,
}

/// What replacing the whole series with a release would do.
#[derive(Debug, Serialize)]
pub(super) struct WholeSeries {
    title: String,
    /// The pack's size in bytes, as the indexer gave it.
    size: Option<i64>,
    /// What's free where the series' library is, in bytes; None when it can't be read.
    free: Option<u64>,
    seasons: Vec<SeasonPart>,
    /// How many files on disk it replaces in all.
    replaces: usize,
    /// In words: "took episodes 1–28 from a pack (1–28 replacing the file on disk); …".
    said: String,
}

fn conflict(why: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, why)
}

/// What replacing the whole series with release `id` takes, or why it can't.
async fn plan(pool: &SqlitePool, id: i64) -> Result<(Part, WholeSeries), ApiError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        title: String,
        size: Option<i64>,
        accepted: bool,
        decision: String,
        wanted_series_id: Option<i64>,
        season: Option<i64>,
        episode: Option<i64>,
        from_soulseek: bool,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT d.title, d.size, d.accepted, d.decision, s.wanted_series_id, s.season, s.episode,
                d.soulseek IS NOT NULL AS from_soulseek
         FROM release_decisions d JOIN searches s ON s.id = d.search_id WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such release"));
    };
    let (Some(series), Some(season), None, false) = (
        row.wanted_series_id,
        row.season,
        row.episode,
        row.from_soulseek,
    ) else {
        return Err(conflict(
            "only a pack a season's search found can replace the whole series",
        ));
    };
    let decision: serde_json::Value = serde_json::from_str(&row.decision)?;
    if !row.accepted {
        let why = decision["rejections"][0]
            .as_str()
            .unwrap_or("no reason recorded");
        return Err(conflict(format!("it isn't accepted: {why}")));
    }
    let target = Target::Series {
        id: series,
        season,
        episode: None,
    };
    let Some(wanted) = search::load_wanted(pool, target).await? else {
        return Err(conflict("the series isn't wanted any more"));
    };
    let order = search::episode_order(pool, &wanted).await?;
    let mut release = crate::release::parse(&row.title);
    let Ok(Episodes::Seasons(seasons)) = search::in_order(&order, &release.episodes)
        .ok()
        .filter(|_| search::holds_every_season(&order, &release.episodes))
        .ok_or(())
    else {
        return Err(conflict(
            "it doesn't hold every season TMDB lists for the series",
        ));
    };
    release.episodes = Episodes::Seasons(seasons.clone());
    let part = match crate::rss::whole_series(
        pool, series, season, &seasons, &wanted, &release, &decision,
    )
    .await?
    {
        Ok(part) => part,
        Err(why) => return Err(conflict(why)),
    };
    let replaced = |s: i64| part.replaces.iter().filter(|r| r.season == Some(s)).count();
    let seasons = std::iter::once((part.season, part.episodes.clone()))
        .chain(part.others.iter().cloned())
        .map(|(season, episodes)| SeasonPart {
            season,
            replaces: replaced(season),
            episodes,
        })
        .collect();
    let view = WholeSeries {
        title: row.title,
        size: row.size,
        free: free_space(pool, series).await?,
        seasons,
        replaces: part.replaces.len(),
        said: part.said(),
    };
    Ok((part, view))
}

/// What's free on the file system of the series' library.
async fn free_space(pool: &SqlitePool, wanted_series_id: i64) -> sqlx::Result<Option<u64>> {
    let path: Option<String> = sqlx::query_scalar(
        "SELECT l.path FROM wanted_series w
         JOIN libraries l ON l.id = coalesce(w.library_id,
             (SELECT s.library_id FROM series s WHERE s.id = w.series_id))
         WHERE w.id = ?",
    )
    .bind(wanted_series_id)
    .fetch_optional(pool)
    .await?;
    Ok(path.and_then(|p| {
        crate::disk::space(std::path::Path::new(&p))
            .ok()
            .map(|s| s.free)
    }))
}

/// What replacing the whole series with this release would take and replace.
pub(super) async fn preview(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<WholeSeries>, ApiError> {
    plan(&state.pool, id).await.map(|(_, view)| Json(view))
}

/// Grabs the release to replace the whole series, as [`preview`] says.
pub(super) async fn replace(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<Download>, ApiError> {
    let Some(pipeline) = state.pipeline.as_deref() else {
        return Err(conflict(
            "downloads are off; MELETE_DOWNLOADS=on with Deluge's URL and password turns them on",
        ));
    };
    let (part, _) = plan(&state.pool, id).await?;
    let only = downloads::Only {
        episodes: &part.episodes,
        replaces: &part.replaces,
        others: &part.others,
    };
    downloads::grab_only(
        &state.pool,
        &pipeline.deluge,
        &pipeline.fetcher,
        id,
        Some(only),
    )
    .await?
    .map(Json)
    .map_err(refused)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::header;
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::config::Secret;
    use crate::deluge;
    use crate::downloads::{Fetcher, Pipeline};
    use crate::rss::tests::{indexer, releases, setup, want_frieren};

    async fn call(
        app: &axum::Router,
        token: &str,
        method: &str,
        release: i64,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/v1/releases/{release}/whole-series"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn a_complete_pack_replaces_the_whole_series_only_when_asked() {
        let pool = setup().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', '/a');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Frieren', 'Frieren', 1);
             INSERT INTO media_files (library_id, rel_path, size, modified_at, series_id, season,
                 episode, first_seen_generation, seen_generation)
             VALUES (1, 'Frieren/Frieren.S01E01.2160p.BluRay.REMUX.HEVC-GRP.mkv', 1, 0, 1, 1, 1, 1, 1),
                    (1, 'Frieren/Frieren.S01E02.2160p.BluRay.REMUX.HEVC-GRP.mkv', 1, 0, 1, 1, 2, 1, 1);
             INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (209867, 424536, 'Frieren', 0);
             INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, air_date) VALUES
                 (209867, 1, 1, 1, '2023-09-29'), (209867, 1, 2, 2, '2023-09-29'),
                 (209867, 2, 1, 3, '2024-09-29');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let frieren = want_frieren(&pool, Some(1)).await;
        sqlx::query("UPDATE wanted_seasons SET monitored = 1 WHERE wanted_series_id = ?")
            .bind(frieren)
            .execute(&pool)
            .await
            .unwrap();
        let complete = "Frieren.Beyond.Journeys.End.Complete.Series.1080p.BluRay.x264-GRP";
        let season_pack = "Frieren.Beyond.Journeys.End.S01.1080p.BluRay.x264-GRP";
        let feed = indexer(&pool, "[5000]").await;
        feed.lock().unwrap().0 = releases(&[(complete, ""), (season_pack, "")]);
        let client = crate::torznab::Client::new().unwrap();
        let season = Target::Series {
            id: frieren,
            season: 1,
            episode: None,
        };
        let search = search::search(&pool, &client, None, season)
            .await
            .unwrap()
            .unwrap();
        let view = search::get(&pool, search).await.unwrap().unwrap();
        let release = |title: &str| view.releases.iter().find(|r| r.title == title).unwrap();
        assert!(release(complete).accepted && release(complete).whole_series);
        assert!(!release(season_pack).whole_series);

        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let token = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let off = super::super::routes(pool.clone(), None, None);
        // What it would do: every episode, the remuxes replaced whatever the profile says.
        let (status, plan) = call(&off, &token, "GET", release(complete).id).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            plan["seasons"],
            json!([
                {"season": 1, "episodes": [1, 2], "replaces": 2},
                {"season": 2, "episodes": [1], "replaces": 0}
            ])
        );
        assert_eq!(plan["replaces"], 2);
        let (status, why) = call(&off, &token, "GET", release(season_pack).id).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            why["error"].as_str().unwrap().contains("every season"),
            "{why}"
        );
        assert_eq!(
            call(&off, &token, "GET", 999).await.0,
            StatusCode::NOT_FOUND
        );
        // Downloads off: nothing grabbed.
        assert_eq!(
            call(&off, &token, "POST", release(complete).id).await.0,
            StatusCode::CONFLICT
        );

        let (url, deluge_seen) = deluge::testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: Fetcher::new().unwrap(),
            seedbox: None,
        });
        let app = super::super::routes(pool.clone(), Some(pipeline), None);
        let (status, download) = call(&app, &token, "POST", release(complete).id).await;
        assert_eq!(status, StatusCode::OK, "{download}");
        assert_eq!(deluge_seen.lock().unwrap().torrents.len(), 1);
        let (episodes, seasons, replaces): (String, String, String) =
            sqlx::query_as("SELECT episodes, seasons, replaces FROM downloads WHERE title = ?")
                .bind(complete)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            (episodes.as_str(), seasons.as_str()),
            ("[1,2]", r#"{"2":[1]}"#)
        );
        let replaces: Vec<crate::upgrades::Replaced> = serde_json::from_str(&replaces).unwrap();
        assert_eq!(replaces.len(), 2);
    }
}
