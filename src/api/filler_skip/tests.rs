use std::collections::HashMap;

use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// How many of One Piece's episodes the fixture has: enough for its first runs of filler.
const EPISODES: i64 = 70;

struct Fixture {
    pool: SqlitePool,
    app: Router,
    /// Two viewers, each with their own switch.
    users: [(i64, String); 2],
    /// What the shipped filler data says each episode is, by its number.
    marks: HashMap<i64, Mark>,
}

impl Fixture {
    fn filler(&self, n: i64) -> bool {
        self.marks.get(&n) == Some(&Mark::Filler)
    }

    /// The first filler episode right after a story one.
    fn filler_start(&self) -> i64 {
        (2..=EPISODES)
            .find(|&n| self.filler(n) && !self.filler(n - 1))
            .expect("the data has filler in One Piece's first episodes")
    }

    /// The first episode from `n` on that isn't filler.
    fn story_from(&self, n: i64) -> i64 {
        (n..=EPISODES)
            .find(|&n| !self.filler(n))
            .expect("story after the filler")
    }
}

/// One Piece, in the filler data shipped with Melete, as series 1 in library 1: its first
/// episodes in season 1 on TMDB on the days the data dates them, each with a file whose id is
/// its number. Series 2, in library 2, has no filler data.
async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'anime', 'shows', '/a', 'anime'), (2, 'shows', 'shows', '/s', NULL);
         INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (37854, 'One Piece', 0);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES
             (1, 1, 'One Piece', 'One Piece', 1, 'matched', 37854),
             (2, 2, 'Other', 'Other', 1, NULL, NULL);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let rows = crate::playlist_import::rows(include_str!("../../../data/fillerlists/all.csv"));
    let column = |name: &str| rows[0].iter().position(|h| h == name).unwrap();
    let (show, number, airdate) = (column("show"), column("n"), column("airdate"));
    for row in rows
        .iter()
        .filter(|r| r.get(show).is_some_and(|s| s == "one-piece"))
    {
        let n: i64 = row[number].parse().unwrap();
        if n > EPISODES {
            continue;
        }
        sqlx::query(
            "INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, air_date)
                 VALUES (37854, 1, ?1, 5000 + ?1, ?2)",
        )
        .bind(n)
        .bind(&row[airdate])
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
                 season, episode, first_seen_generation, seen_generation)
                 VALUES (?1, 1, 'One Piece/' || ?1 || '.mkv', 1, 1, 1, 1, ?1, 1, 1)",
        )
        .bind(n)
        .execute(&pool)
        .await
        .unwrap();
    }
    let marks = crate::filler::marks(&pool, 37854)
        .await
        .unwrap()
        .into_iter()
        .map(|(tmdb_id, mark)| (tmdb_id - 5000, mark))
        .collect();
    let mut users = Vec::new();
    for name in ["alice", "bob"] {
        let user = auth::testing::user(&pool, name, false).await;
        let (_, token) = auth::issue_token(&pool, user.id, TokenKind::Session, "test")
            .await
            .unwrap();
        users.push((user.id, token));
    }
    Fixture {
        app: routes(pool.clone()).merge(super::super::next_up::routes(pool.clone())),
        pool,
        users: users.try_into().ok().unwrap(),
        marks,
    }
}

async fn send(
    f: &Fixture,
    who: usize,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", f.users[who].1))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn skip(f: &Fixture, who: usize, series: i64, on: bool) -> (u16, Value) {
    let uri = format!("/api/v1/me/skip-filler/series/{series}");
    send(f, who, "PUT", &uri, Some(json!({ "skip_filler": on }))).await
}

/// Records file `file` as watched by user `who` at `at`.
async fn watched(f: &Fixture, who: usize, file: i64, at: i64) {
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at) VALUES (?, ?, 0, 1, 1, ?)",
    )
    .bind(f.users[who].0)
    .bind(file)
    .bind(at)
    .execute(&f.pool)
    .await
    .unwrap();
}

/// The file Next Up offers user `who` for One Piece, if any.
async fn next_up(f: &Fixture, who: usize) -> Option<i64> {
    let (status, body) = send(f, who, "GET", "/api/v1/me/next-up", None).await;
    assert_eq!(status, 200);
    body.as_array()
        .unwrap()
        .iter()
        .find(|item| item["series_id"] == 1)
        .map(|item| item["file_id"].as_i64().unwrap())
}

#[tokio::test]
async fn next_up_passes_over_filler_only_for_whoever_turned_skipping_on() {
    let f = fixture().await;
    let start = f.filler_start();
    let story = f.story_from(start);
    assert!(story > start);
    for who in [0, 1] {
        watched(&f, who, start - 1, 10).await;
        assert_eq!(next_up(&f, who).await, Some(start), "off, as it starts");
    }

    assert_eq!(
        skip(&f, 0, 1, true).await,
        (200, json!({ "skip_filler": true }))
    );
    assert_eq!(
        next_up(&f, 0).await,
        Some(story),
        "the filler run passed over"
    );
    assert_eq!(
        next_up(&f, 1).await,
        Some(start),
        "the other viewer's is off"
    );

    // A filler episode chosen and watched counts as watched as any other.
    watched(&f, 1, start, 20).await;
    assert_eq!(next_up(&f, 1).await, Some(start + 1));

    assert_eq!(
        skip(&f, 0, 1, false).await,
        (200, json!({ "skip_filler": false }))
    );
    assert_eq!(next_up(&f, 0).await, Some(start), "off again");
}

#[tokio::test]
async fn mixed_and_unmarked_episodes_are_never_passed_over() {
    let f = fixture().await;
    skip(&f, 0, 1, true).await;
    skip(&f, 1, 1, true).await;

    // A mixed episode right after filler is story.
    let mixed = (2..=EPISODES)
        .find(|&n| f.marks.get(&n) == Some(&Mark::Mixed) && f.filler(n - 1))
        .expect("the data has a mixed episode right after filler");
    watched(&f, 0, mixed - 1, 10).await;
    assert_eq!(next_up(&f, 0).await, Some(mixed));

    // A file holding the filler run's last episode and the story one after it is story.
    let start = f.filler_start();
    let story = f.story_from(start);
    watched(&f, 1, start - 1, 10).await;
    sqlx::query("DELETE FROM media_files WHERE id = ?")
        .bind(story)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE media_files SET episode_end = ?1 WHERE id = ?1 - 1")
        .bind(story)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(next_up(&f, 1).await, Some(story - 1));

    // An episode the data's mark can't be matched to (no air date on TMDB yet, or newer than
    // the shipped copy) has no mark, so it's story.
    sqlx::query("UPDATE tmdb_episodes SET air_date = NULL WHERE tmdb_id = 5000 + ?")
        .bind(start)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(next_up(&f, 1).await, Some(start));
}

#[tokio::test]
async fn the_switch_is_each_viewers_own_per_series_and_as_visible_as_the_series() {
    let f = fixture().await;
    let state = |who, series| {
        let uri = format!("/api/v1/me/skip-filler/series/{series}");
        let f = &f;
        async move { send(f, who, "GET", &uri, None).await }
    };
    assert_eq!(state(0, 1).await, (200, json!({ "skip_filler": false })));
    assert_eq!(skip(&f, 0, 1, true).await.0, 200);
    assert_eq!(skip(&f, 0, 1, true).await.0, 200, "turned on twice");
    assert_eq!(state(0, 1).await, (200, json!({ "skip_filler": true })));
    assert_eq!(
        state(0, 2).await.1,
        json!({ "skip_filler": false }),
        "per series"
    );
    assert_eq!(
        state(1, 1).await.1,
        json!({ "skip_filler": false }),
        "per viewer"
    );

    assert_eq!(state(0, 99).await.0, 404);
    assert_eq!(skip(&f, 0, 99, true).await.0, 404);
    let (status, _) = send(
        &f,
        0,
        "PUT",
        "/api/v1/me/skip-filler/series/1",
        Some(json!({})),
    )
    .await;
    assert!((400..500).contains(&status), "no skip_filler: {status}");

    // A viewer kept to library 2 can neither read nor set it for a series in library 1.
    let kept = crate::access::Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    crate::access::set_restriction(&f.pool, f.users[1].0, Some(&kept))
        .await
        .unwrap();
    assert_eq!(state(1, 1).await.0, 404);
    assert_eq!(skip(&f, 1, 1, true).await.0, 404);
    assert_eq!(state(1, 2).await.0, 200);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM filler_skips WHERE user_id = ?")
        .bind(f.users[1].0)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);

    // Signed out, nothing.
    let request = Request::get("/api/v1/me/skip-filler/series/1")
        .body(Body::empty())
        .unwrap();
    assert_eq!(f.app.clone().oneshot(request).await.unwrap().status(), 401);
}
