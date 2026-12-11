//! Likely to watch: titles that fit someone's taste are kept, only with the local AI built in
//! and on.

use super::*;

/// Turns the local AI on, as an admin does in Settings.
async fn turn_on(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0)",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// Fourteen films: Space heist, which Alice finished, Space war beside it, and twelve far
/// from both; each never watched otherwise and in since long ago. Returns the pool.
async fn library() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/m');",
    )
    .execute(&pool)
    .await
    .unwrap();
    for id in 1..=14_i64 {
        sqlx::query(
            "INSERT INTO tmdb_movies (tmdb_id, title, year, genres, fetched_at)
                 VALUES (?1, 'Film ' || ?1, 2000, '[]', 0);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (?1, 1, 'F' || ?1, 'F' || ?1, 1, 'matched', ?1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 first_seen_generation, seen_generation)
                 VALUES (?1, 1, 'F' || ?1 || '/f.mkv', 1000, 1, ?1, 1, 1)",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    }
    #[cfg(feature = "local-ai")]
    for id in 1..=14_i64 {
        let angle = id as f32 / 10.0;
        let v: Vec<f32> = match id {
            1 => vec![1.0, 0.0, 0.0, 0.0],
            2 => vec![0.95, 0.31, 0.0, 0.0],
            _ => vec![0.0, 0.0, angle.cos(), angle.sin()],
        };
        sqlx::query(
            "INSERT INTO tmdb_movie_vectors (tmdb_id, model, digest, vector, made_at)
                 VALUES (?, ?, ?, ?, 0)",
        )
        .bind(id)
        .bind(crate::local_ai::catalogue::TEXT_ENCODER.id)
        .bind(vec![0_u8; 32])
        .bind(crate::local_ai::vectors::to_blob(&v))
        .execute(&pool)
        .await
        .unwrap();
    }
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at) VALUES (?, 1, 0, 1, 1, ?)",
    )
    .bind(alice)
    .bind(unix_now())
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn suggested(pool: &SqlitePool) -> Vec<i64> {
    let mut ids: Vec<i64> = suggestions(pool, &[])
        .await
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn with_the_local_ai_off_taste_keeps_nothing() {
    let pool = library().await;
    assert_eq!(suggested(&pool).await, (2..=14).collect::<Vec<_>>());
}

#[cfg(not(feature = "local-ai"))]
#[tokio::test]
async fn in_a_build_without_the_local_ai_turning_it_on_changes_nothing() {
    let pool = library().await;
    turn_on(&pool).await;
    assert_eq!(suggested(&pool).await, (2..=14).collect::<Vec<_>>());
}

#[cfg(feature = "local-ai")]
#[tokio::test]
async fn with_the_local_ai_on_what_fits_someones_taste_is_kept() {
    let pool = library().await;
    turn_on(&pool).await;
    // Alice's picks, twelve of the thirteen she hasn't watched, Space war first, are kept.
    let left = suggested(&pool).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_ne!(left[0], 2);
    // Someone who stopped using Melete has no say, and what only she watched is suggested too.
    sqlx::raw_sql(
        "UPDATE users SET created_at = 0; UPDATE playback_progress SET updated_at = 0;
         UPDATE tokens SET created_at = 0, last_used_at = NULL;",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(suggested(&pool).await, (1..=14).collect::<Vec<_>>());
}
