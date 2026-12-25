use super::*;

/// Person 1 on devices 1 and 2; file 1, an episode, and file 2, a film.
async fn pool() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "viewer", false).await;
    assert_eq!(user.id, 1);
    for _ in 0..2 {
        crate::auth::issue_token(&pool, 1, crate::auth::TokenKind::Session, "device")
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s'),
             (2, 'movies', 'movies', '/m');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (7, 1, 'Show', 'Show', 1);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (9, 2, 'Film', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 series_id, season, episode, first_seen_generation, seen_generation)
             VALUES (1, 1, 'Show/1.mkv', 1, 1, NULL, 7, 2, 5, 1, 1),
                 (2, 2, 'Film/f.mkv', 1, 1, 9, NULL, NULL, NULL, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// 1,000,000 seconds after the epoch, in milliseconds: when the tests start.
const START: i64 = 1_000_000_000;

fn at(position: f64) -> Report<'static> {
    Report {
        user_id: 1,
        token_id: 1,
        file_id: 1,
        party_id: None,
        position,
        duration: Some(1000.0),
        finished: position >= 900.0,
        from: 0.0,
        audio_language: None,
    }
}

/// Reports each position at its second after the start, and gives every viewing's played
/// seconds and whether it finished, oldest first.
async fn after(pool: &SqlitePool, reports: &[(i64, f64)]) -> Vec<(i64, bool)> {
    for (second, position) in reports {
        report(pool, &at(*position), START + second * 1000)
            .await
            .unwrap();
    }
    viewings(pool).await
}

async fn viewings(pool: &SqlitePool) -> Vec<(i64, bool)> {
    sqlx::query_as("SELECT played_ms / 1000, finished FROM watch_history ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// The device asked for its stream link this many seconds after the start.
async fn link(pool: &SqlitePool, second: i64) {
    sqlx::query(
        "INSERT INTO play_sessions (token_hash, token_id, file_id, created_at, expires_at)
         VALUES (randomblob(32), 1, 1, ?, 9999999999)",
    )
    .bind(START / 1000 + second)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn time_counts_only_what_was_really_played() {
    // Playing through.
    let played = after(&pool().await, &[(0, 0.0), (10, 10.0), (20, 20.0)]).await;
    assert_eq!(played, [(20, false)]);
    // Paused for twenty minutes, then on.
    let paused = [(0, 0.0), (10, 10.0), (1210, 10.0), (1220, 20.0)];
    assert_eq!(after(&pool().await, &paused).await, [(20, false)]);
    // Skipping ahead adds the time that passed, not the part skipped.
    let skipped = [(0, 0.0), (10, 500.0), (20, 510.0)];
    assert_eq!(after(&pool().await, &skipped).await, [(20, false)]);
    // Skipping back takes nothing away.
    let back = [(0, 0.0), (100, 100.0), (110, 50.0), (120, 60.0)];
    assert_eq!(after(&pool().await, &back).await, [(110, false)]);
    // At double speed, the time it took.
    let fast = [(0, 0.0), (10, 20.0), (20, 40.0)];
    assert_eq!(after(&pool().await, &fast).await, [(20, false)]);
}

#[tokio::test]
async fn one_viewing_never_counts_more_than_the_files_length() {
    let mut reports = vec![(0, 0.0)];
    for round in 0..5 {
        reports.push((round * 600 + 500, 800.0));
        reports.push((round * 600 + 501, 300.0));
    }
    assert_eq!(after(&pool().await, &reports).await, [(1000, false)]);
}

#[tokio::test]
async fn a_clock_set_back_takes_nothing_away() {
    let played = after(
        &pool().await,
        &[(100, 0.0), (110, 10.0), (50, 20.0), (120, 30.0)],
    )
    .await;
    assert_eq!(played, [(20, false)]);
}

/// Movie, series, season and episode.
type Title = (Option<i64>, Option<i64>, Option<i64>, Option<i64>);

#[tokio::test]
async fn a_long_gap_or_another_device_or_file_is_another_viewing() {
    let pool = pool().await;
    after(&pool, &[(0, 0.0), (10, 10.0)]).await;
    let gap = APART_MS / 1000;
    let played = after(&pool, &[(10 + gap, 10.0), (11 + 2 * gap, 20.0)]).await;
    assert_eq!(played, [(10, false), (0, false)]);
    let other = Report {
        token_id: 2,
        ..at(5.0)
    };
    report(&pool, &other, START).await.unwrap();
    let film = Report {
        file_id: 2,
        ..at(5.0)
    };
    report(&pool, &film, START).await.unwrap();
    assert_eq!(viewings(&pool).await.len(), 4);
    let titles: Vec<Title> = sqlx::query_as(
        "SELECT movie_id, series_id, season, episode FROM watch_history WHERE id IN (1, 4)
         ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        titles,
        [
            (None, Some(7), Some(2), Some(5)),
            (Some(9), None, None, None)
        ]
    );
}

#[tokio::test]
async fn finishing_stays_with_the_viewing_and_starting_over_is_a_new_one() {
    let pool = pool().await;
    let once = after(&pool, &[(0, 850.0), (60, 910.0), (70, 870.0), (110, 910.0)]).await;
    assert_eq!(once, [(100, true)]);
    let again = after(&pool, &[(120, 5.0), (130, 15.0)]).await;
    assert_eq!(again, [(100, true), (10, false)]);
}

#[tokio::test]
async fn the_first_report_counts_from_the_stream_link() {
    // Only as it stops: ten minutes in, ten minutes after asking.
    let only = pool().await;
    link(&only, 0).await;
    assert_eq!(after(&only, &[(600, 590.0)]).await, [(590, false)]);
    let started: i64 = sqlx::query_scalar("SELECT started_at FROM watch_history")
        .fetch_one(&only)
        .await
        .unwrap();
    assert_eq!(started, START + 10_000);
    // Carried on from 580, it played ten seconds.
    let resumed = pool().await;
    link(&resumed, 0).await;
    let r = Report {
        from: 580.0,
        ..at(590.0)
    };
    report(&resumed, &r, START + 600_000).await.unwrap();
    assert_eq!(viewings(&resumed).await, [(10, false)]);
    // Without a link there's no telling.
    assert_eq!(after(&pool().await, &[(600, 590.0)]).await, [(0, false)]);
}

#[tokio::test]
async fn the_audio_last_heard_is_kept_and_silence_forgets_nothing() {
    let pool = pool().await;
    for (second, language) in [(0, Some("eng")), (10, Some("jpn")), (20, None)] {
        let r = Report {
            audio_language: language,
            ..at(second as f64)
        };
        report(&pool, &r, START + second * 1000).await.unwrap();
    }
    let kept: Option<String> = sqlx::query_scalar("SELECT audio_language FROM watch_history")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept.as_deref(), Some("jpn"));
}

#[tokio::test]
async fn it_goes_with_the_account_and_outlives_the_file_and_the_session() {
    let pool = pool().await;
    after(&pool, &[(0, 0.0), (10, 10.0)]).await;
    sqlx::raw_sql("DELETE FROM media_files WHERE id = 1; DELETE FROM tokens;")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(viewings(&pool).await, [(10, false)]);
    sqlx::query("DELETE FROM users WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(viewings(&pool).await.is_empty());
}

#[tokio::test]
async fn marking_several_by_hand_skips_those_watched_and_can_be_taken_back() {
    let pool = pool().await;
    after(&pool, &[(0, 0.0), (10, 10.0)]).await;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
         VALUES (1, 1, 0, 1, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    by_hand(&mut conn, 1, &[1, 2, 99], true, START)
        .await
        .unwrap();
    drop(conn);
    assert_eq!(viewings(&pool).await, [(10, false), (0, true)]);
    let mut conn = pool.acquire().await.unwrap();
    by_hand(&mut conn, 1, &[1, 2], false, START).await.unwrap();
    drop(conn);
    assert_eq!(viewings(&pool).await, [(10, false)]);
}

#[tokio::test]
async fn nothing_is_kept_while_its_off_nor_added_once_its_on_again() {
    let pool = pool().await;
    link(&pool, 0).await;
    after(&pool, &[(0, 0.0), (10, 10.0)]).await;
    let turn = async |on: bool, second: i64| {
        crate::own_history::keep(&pool, 1, on, START + second * 1000)
            .await
            .unwrap();
    };
    turn(false, 10).await;
    assert_eq!(after(&pool, &[(310, 310.0)]).await, [(10, false)]);
    let mut conn = pool.acquire().await.unwrap();
    by_hand(&mut conn, 1, &[2], true, START).await.unwrap();
    drop(conn);
    // On again after ten minutes: only what's watched from then counts, as a viewing of its
    // own, though the same stream link plays on.
    turn(true, 600).await;
    let on = after(&pool, &[(605, 605.0), (615, 615.0)]).await;
    assert_eq!(on, [(10, false), (15, false)]);
    // Turning on what's on moves nothing.
    turn(true, 616).await;
    assert_eq!(after(&pool, &[(625, 625.0)]).await[1], (25, false));
}
