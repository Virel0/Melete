use super::*;

const NOW: i64 = 1_000_000_000;

async fn setup() -> (SqlitePool, i64, i64) {
    let pool = crate::db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob = crate::auth::testing::user(&pool, "bob", false).await.id;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m'),
             (2, 'shows', 'shows', '/s');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'A', 'A', 1), (2, 1, 'B', 'B', 1), (3, 1, 'C', 'C', 1),
                    (4, 1, 'D', 'D', 1), (5, 1, 'E', 'E', 1);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (3, 2, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES
             (10, 1, 'A/a.mkv', 1, 1, 1, 1, 1), (20, 1, 'B/b.mkv', 1, 1, 2, 1, 1),
             (30, 1, 'C/c.mkv', 1, 1, 3, 1, 1), (40, 1, 'D/d.mkv', 1, 1, 4, 1, 1),
             (50, 1, 'E/e.mkv', 1, 1, 5, 1, 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (60, 2, 'Show/S01E01.mkv', 1, 1, 3, 1, 1, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    (pool, alice, bob)
}

const SHOWN: [i64; 5] = [1, 2, 3, 4, 5];

/// Searches `phrase`, opens `title` and, when `played` is some, reports reaching that far in
/// its file (`file`); the search's id.
async fn pick(
    pool: &SqlitePool,
    user: i64,
    phrase: &str,
    title: i64,
    played: Option<(i64, f64)>,
    at: i64,
) -> i64 {
    let id = remember(pool, user, Kind::Movie, phrase, &SHOWN, at)
        .await
        .unwrap()
        .unwrap();
    assert!(opened(pool, user, id, title, at).await.unwrap());
    if let Some((file, position)) = played {
        played_to(pool, user, file, position, at + 60).await;
    }
    id
}

async fn played_to(pool: &SqlitePool, user: i64, file: i64, position: f64, at: i64) {
    played(pool, user, file, position, false, at).await.unwrap();
}

#[tokio::test]
async fn watching_moves_a_title_up_for_the_same_person_and_the_same_words_only() {
    let (pool, alice, bob) = setup().await;
    // Alice opened the fourth result and watched 20 minutes of it.
    pick(
        &pool,
        alice,
        "a slow crime film",
        4,
        Some((40, 1_200.0)),
        NOW,
    )
    .await;
    let lifts_now = lifts(
        &pool,
        alice,
        Kind::Movie,
        "A Slow, Crime Film!",
        NOW + 7_200,
    )
    .await
    .unwrap();
    assert_eq!(lifts_now.get(&4), Some(&3));
    assert_eq!(reorder(&SHOWN, &lifts_now), [3, 0, 1, 2, 4]);
    // Not for Bob, other words, or series.
    let none = |found: HashMap<i64, i64>| assert!(found.is_empty(), "{found:?}");
    none(
        lifts(&pool, bob, Kind::Movie, "a slow crime film", NOW)
            .await
            .unwrap(),
    );
    none(
        lifts(&pool, alice, Kind::Movie, "a fast crime film", NOW)
            .await
            .unwrap(),
    );
    none(
        lifts(&pool, alice, Kind::Series, "a slow crime film", NOW)
            .await
            .unwrap(),
    );
}

#[tokio::test]
async fn opening_counts_less_than_watching_and_the_first_result_least() {
    let now = NOW + 7_200;
    let outcome = |place, furthest_seconds, finished| Outcome {
        place,
        furthest_seconds,
        finished,
        last_played_at: Some(NOW),
    };
    let opened_only = weight(&outcome(2, None, false), now);
    let playing = weight(&outcome(2, Some(300.0), false), now);
    let watched = weight(&outcome(2, Some(WATCHED_SECONDS), false), now);
    let finished = weight(&outcome(2, Some(10.0), true), now);
    assert!(
        opened_only < playing && playing < watched,
        "{opened_only} {playing} {watched}"
    );
    assert!((finished - watched).abs() < f64::EPSILON);
    let first = weight(&outcome(0, Some(WATCHED_SECONDS), false), now);
    assert!(first < watched, "the top result is what people open anyway");
}

#[tokio::test]
async fn giving_up_early_moves_a_title_down_once_it_has_stopped() {
    let (pool, alice, _) = setup().await;
    pick(&pool, alice, "cosy", 2, Some((20, 60.0)), NOW).await;
    // Still playing, perhaps: a play that may go on counts for it.
    let soon = lifts(&pool, alice, Kind::Movie, "cosy", NOW + 600)
        .await
        .unwrap();
    assert_eq!(soon.get(&2), Some(&2));
    // Half an hour with no more of it: given up.
    let later = NOW + 60 + STOPPED_AFTER;
    let found = lifts(&pool, alice, Kind::Movie, "cosy", later)
        .await
        .unwrap();
    assert_eq!(found.get(&2), Some(&-1));
    assert_eq!(reorder(&SHOWN, &found), [0, 2, 1, 3, 4]);
}

#[tokio::test]
async fn a_title_moves_at_most_three_places_however_often_it_was_chosen() {
    let (pool, alice, _) = setup().await;
    for day in 0..5 {
        pick(
            &pool,
            alice,
            "heist",
            5,
            Some((50, 3_000.0)),
            NOW + day * 86_400,
        )
        .await;
    }
    let found = lifts(&pool, alice, Kind::Movie, "heist", NOW + 5 * 86_400)
        .await
        .unwrap();
    assert_eq!(found.get(&5), Some(&MOST_PLACES));
    assert_eq!(reorder(&SHOWN, &found), [0, 4, 1, 2, 3]);
}

#[tokio::test]
async fn plays_count_only_for_the_opened_title_and_within_a_day() {
    let (pool, alice, bob) = setup().await;
    let id = pick(&pool, alice, "space", 3, None, NOW).await;
    // Another title's file, Bob's play, and a play two days on change nothing.
    played_to(&pool, alice, 20, 2_000.0, NOW + 60).await;
    played_to(&pool, bob, 30, 2_000.0, NOW + 60).await;
    played_to(&pool, alice, 30, 2_000.0, NOW + 2 * 86_400).await;
    let furthest: Option<f64> = sqlx::query_scalar(
        "SELECT furthest_seconds FROM search_memory_results WHERE search_id = ? AND title_id = 3",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(furthest, None);
    // A series opened from a search counts its episodes' plays.
    let shows = remember(&pool, alice, Kind::Series, "space", &[3], NOW)
        .await
        .unwrap()
        .unwrap();
    assert!(opened(&pool, alice, shows, 3, NOW).await.unwrap());
    played_to(&pool, alice, 60, 900.0, NOW + 60).await;
    let found = lifts(&pool, alice, Kind::Series, "space", NOW + 120)
        .await
        .unwrap();
    // The first result, watched: half of 3, rounded.
    assert_eq!(found.get(&3), Some(&2));
    let movies = lifts(&pool, alice, Kind::Movie, "space", NOW + 120)
        .await
        .unwrap();
    assert_eq!(
        movies.get(&3),
        Some(&1),
        "the movie with the same id was only opened"
    );
}

#[tokio::test]
async fn opening_needs_your_own_search_and_one_of_its_results() {
    let (pool, alice, bob) = setup().await;
    let id = remember(&pool, alice, Kind::Movie, "noir", &[1, 2], NOW)
        .await
        .unwrap()
        .unwrap();
    assert!(!opened(&pool, bob, id, 1, NOW).await.unwrap());
    assert!(!opened(&pool, alice, id, 3, NOW).await.unwrap());
    assert!(!opened(&pool, alice, id + 1, 1, NOW).await.unwrap());
    assert!(opened(&pool, alice, id, 2, NOW).await.unwrap());
    // Nothing kept for no words or no results.
    assert_eq!(
        remember(&pool, alice, Kind::Movie, " ?! ", &[1], NOW)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        remember(&pool, alice, Kind::Movie, "noir", &[], NOW)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn searches_are_forgotten_after_a_year_unopened_ones_after_a_day_and_all_when_off() {
    let (pool, alice, bob) = setup().await;
    let old = pick(&pool, alice, "old", 1, None, NOW - KEEP_FOR - 1).await;
    let kept = pick(&pool, alice, "kept", 1, None, NOW - 30 * 86_400).await;
    let unopened = remember(&pool, alice, Kind::Movie, "x", &[1], NOW - UNOPENED_FOR - 1)
        .await
        .unwrap()
        .unwrap();
    let fresh = remember(&pool, bob, Kind::Movie, "x", &[1], NOW - 60)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(prune(&pool, NOW).await.unwrap(), 2);
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM search_memory ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, [kept, fresh]);
    assert!(!left.contains(&old) && !left.contains(&unopened));
    // Each person clears only their own.
    assert_eq!(forget(&pool, alice).await.unwrap(), 1);
    // Turned off, it all goes at the next tidy.
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_SEARCH_MEMORY', 'off', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(!on(&pool).await.unwrap());
    assert_eq!(prune(&pool, NOW).await.unwrap(), 1);
}

#[test]
fn ties_keep_the_searchs_order_and_a_lifted_title_goes_ahead() {
    let lifted = HashMap::from([(3, 2), (5, -1)]);
    // 3 moves from third to first; 5 stays last, as nothing comes after it.
    assert_eq!(reorder(&SHOWN, &lifted), [2, 0, 1, 3, 4]);
    let down = HashMap::from([(1, -2)]);
    assert_eq!(reorder(&SHOWN, &down), [1, 2, 0, 3, 4]);
    assert_eq!(reorder(&SHOWN, &HashMap::new()), [0, 1, 2, 3, 4]);
}
