//! Picks and titles like one from vectors made by hand: two subjects (space and dogs) and a
//! third apart (cooking), so which titles lie nearest is known without a model.

use sqlx::SqlitePool;

use super::*;
use crate::ai_picks::{self, Like, Ranked, Status};
use crate::local_ai::catalogue::TEXT_ENCODER;
use crate::local_ai::testing::turn_on;
use crate::local_ai::vectors::to_blob;

/// A unit vector along `v`.
fn unit(v: [f32; 4]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().map(|x| x / norm).collect()
}

async fn vector(pool: &SqlitePool, series: bool, tmdb_id: i64, v: [f32; 4]) {
    let table = if series {
        "tmdb_series_vectors"
    } else {
        "tmdb_movie_vectors"
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {table} (tmdb_id, model, digest, vector, made_at) VALUES (?, ?, ?, ?, 0)"
    )))
    .bind(tmdb_id)
    .bind(TEXT_ENCODER.id)
    .bind(vec![0_u8; 32])
    .bind(to_blob(&unit(v)))
    .execute(pool)
    .await
    .unwrap();
}

/// A movie in `library`, matched to a TMDB entry of the same id, with one file of that id.
async fn movie(pool: &SqlitePool, id: i64, library: i64, title: &str, v: Option<[f32; 4]>) {
    sqlx::query(
        "INSERT INTO tmdb_movies (tmdb_id, title, year, genres, fetched_at)
             VALUES (?1, ?2, 2000, '[]', 0);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (?1, ?3, ?2, ?2, 1, 'matched', ?1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (?1, ?3, ?2, 1, 1, ?1, 1, 1)",
    )
    .bind(id)
    .bind(title)
    .bind(library)
    .execute(pool)
    .await
    .unwrap();
    if let Some(v) = v {
        vector(pool, false, id, v).await;
    }
}

struct Library {
    pool: SqlitePool,
    alice: i64,
    access: Access,
}

/// Movies in the library Alice sees: Space heist (which she finished), Space war, Dog park,
/// Dog show, Cooking, Unmatched (no vector) and Space gone (missing); Space hidden in a
/// library she can't see; and the series Space station.
async fn library() -> Library {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/m'),
             (2, 'kept', 'movies', '/k'), (3, 'shows', 'shows', '/s');",
    )
    .execute(&pool)
    .await
    .unwrap();
    movie(&pool, 1, 1, "Space heist", Some([1.0, 0.0, 0.0, 0.0])).await;
    movie(&pool, 2, 1, "Space war", Some([0.95, 0.31, 0.0, 0.0])).await;
    movie(&pool, 3, 1, "Dog park", Some([0.0, 1.0, 0.0, 0.0])).await;
    movie(&pool, 4, 1, "Dog show", Some([0.0, 0.95, 0.31, 0.0])).await;
    movie(&pool, 5, 1, "Cooking", Some([0.0, 0.0, 0.0, 1.0])).await;
    movie(&pool, 6, 2, "Space hidden", Some([1.0, 0.0, 0.0, 0.0])).await;
    movie(&pool, 7, 1, "Space gone", Some([0.99, 0.14, 0.0, 0.0])).await;
    sqlx::raw_sql(
        "UPDATE movies SET missing_since = 5 WHERE id = 7;
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (8, 1, 'Unmatched', 'Unmatched', 1);
         INSERT INTO tmdb_series (tmdb_id, name, year, genres, fetched_at)
             VALUES (11, 'Space station', 2000, '[]', 0);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (1, 3, 'Station', 'Station', 1, 'matched', 11);",
    )
    .execute(&pool)
    .await
    .unwrap();
    vector(&pool, true, 11, [0.9, 0.0, 0.43, 0.0]).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    sqlx::query(
        "INSERT INTO user_access (user_id, all_libraries, max_age, updated_at) VALUES (?1, 0, NULL, 0);
         INSERT INTO user_libraries (user_id, library_id) VALUES (?1, 1), (?1, 3);
         INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at) VALUES (?1, 1, 0, 1, 1, 10)",
    )
    .bind(alice)
    .execute(&pool)
    .await
    .unwrap();
    turn_on(&pool).await;
    let access = Access::of(&pool, alice, false).await.unwrap();
    Library {
        pool,
        alice,
        access,
    }
}

fn movie_title(id: i64) -> Title {
    Title { series: false, id }
}

fn ids(picks: &[Pick]) -> Vec<(bool, i64)> {
    picks.iter().map(|p| (p.title.series, p.title.id)).collect()
}

#[tokio::test]
async fn picks_lie_nearest_what_was_finished_or_liked_and_only_what_may_be_seen() {
    let l = library().await;
    assert!(answers(&l.pool).await.unwrap());
    let picked = picks(&l.pool, l.alice, &l.access).await.unwrap().unwrap();
    // Not Space heist (finished), Space hidden (another library), Space gone or Unmatched.
    let mut all = ids(&picked);
    assert_eq!(&all[..2], [(false, 2), (true, 1)]);
    all.sort_unstable();
    assert_eq!(
        all,
        [(false, 2), (false, 3), (false, 4), (false, 5), (true, 1)]
    );
    assert_eq!(picked[0].reason, "Because you watched Space heist");

    // A favourite counts as liked, and isn't picked itself.
    sqlx::query("INSERT INTO favourites (user_id, movie_id, added_at) VALUES (?, 3, 20)")
        .bind(l.alice)
        .execute(&l.pool)
        .await
        .unwrap();
    let picked = picks(&l.pool, l.alice, &l.access).await.unwrap().unwrap();
    assert!(!ids(&picked).contains(&(false, 3)));
    let dog_show = picked.iter().find(|p| p.title.id == 4 && !p.title.series);
    assert_eq!(dog_show.unwrap().reason, "Because you like Dog park");
}

#[tokio::test]
async fn titles_like_one_are_the_nearest_that_may_be_seen() {
    let l = library().await;
    let alike = like(&l.pool, movie_title(3), l.alice, &l.access);
    let alike = alike.await.unwrap().unwrap();
    // Not Dog park itself, nor Space heist (watched), Space hidden or Space gone.
    assert_eq!(ids(&alike)[0], (false, 4));
    assert_eq!(alike[0].reason, "Close to Dog park");
    let mut all = ids(&alike);
    all.sort_unstable();
    assert_eq!(all, [(false, 2), (false, 4), (false, 5), (true, 1)]);

    // A title with no vector has none.
    let none = like(&l.pool, movie_title(8), l.alice, &l.access);
    assert_eq!(none.await.unwrap(), None);
}

#[tokio::test]
async fn a_crowded_part_of_the_library_counts_for_less() {
    let l = library().await;
    sqlx::query("INSERT INTO favourites (user_id, movie_id, added_at) VALUES (?, 3, 20)")
        .bind(l.alice)
        .execute(&l.pool)
        .await
        .unwrap();
    // Many space films Alice can't see crowd the space end of the library.
    for id in 20..30 {
        movie(
            &l.pool,
            id,
            2,
            &format!("More space {id}"),
            Some([1.0, 0.05, 0.0, 0.0]),
        )
        .await;
    }
    // Space war and Dog show are as near to what she watched and liked; unknown crowding
    // counts as the same, so the order is the titles'.
    let order = |picks: Vec<Pick>| {
        let near: Vec<i64> = picks
            .iter()
            .filter(|p| !p.title.series && (p.title.id == 2 || p.title.id == 4))
            .map(|p| p.title.id)
            .collect();
        near
    };
    let before = picks(&l.pool, l.alice, &l.access).await.unwrap().unwrap();
    assert_eq!(order(before), [2, 4]);

    assert_eq!(work_out_crowding(&l.pool, 2).await.unwrap(), 18);
    assert_eq!(work_out_crowding(&l.pool, 2).await.unwrap(), 0);
    let unknown: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM tmdb_movie_vectors WHERE crowding IS NULL)
              + (SELECT count(*) FROM tmdb_series_vectors WHERE crowding IS NULL)",
    )
    .fetch_one(&l.pool)
    .await
    .unwrap();
    assert_eq!(unknown, 0);
    let after = picks(&l.pool, l.alice, &l.access).await.unwrap().unwrap();
    assert_eq!(order(after), [4, 2]);
}

#[tokio::test]
async fn featured_for_you_and_titles_like_one_come_from_here_unless_openrouter_is_chosen() {
    let l = library().await;
    let served = ai_picks::for_viewer_with(&l.pool, None, None, l.alice, &l.access);
    let served = served.await.unwrap();
    assert_eq!(served.status, Status::Ready);
    assert_eq!(served.picks.len(), 5);
    let ranked: Vec<_> = served
        .ranked
        .iter()
        .filter_map(Ranked::library)
        .cloned()
        .collect();
    assert_eq!(ranked, served.picks);
    let like = ai_picks::like(&l.pool, None, movie_title(3), l.alice, &l.access);
    assert!(matches!(like.await.unwrap(), Like::Made(p) if p[0].title.id == 4));

    // Someone who has finished nothing: no picks, as every title has its vector.
    let bob = crate::auth::testing::user(&l.pool, "bob", false).await.id;
    let everything = Access::everything();
    let served = ai_picks::for_viewer_with(&l.pool, None, None, bob, &everything);
    assert_eq!(served.await.unwrap().status, Status::NoHistory);
    // While titles wait for theirs, they're being made.
    movie(&l.pool, 40, 1, "New", None).await;
    let served = ai_picks::for_viewer_with(&l.pool, None, None, bob, &everything);
    assert_eq!(served.await.unwrap().status, Status::Working);

    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_AI_PICKS_BY', 'openrouter', 0)",
    )
    .execute(&l.pool)
    .await
    .unwrap();
    assert!(!answers(&l.pool).await.unwrap());
    // AI picks through OpenRouter aren't on.
    let served = ai_picks::for_viewer_with(&l.pool, None, None, l.alice, &l.access);
    assert_eq!(served.await.unwrap().status, Status::Off);
    let like = ai_picks::like(&l.pool, None, movie_title(3), l.alice, &l.access);
    assert_eq!(like.await.unwrap(), Like::Off);
}
