use super::*;

/// Person 1, with edition 1, a novel, and edition 2, an audiobook of 1,000 seconds.
async fn pool() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    assert_eq!(user.id, 1);
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'books', 'books', '/b');
         INSERT INTO book_works (id, key, title) VALUES (7, 'a', 'Book');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title,
                 duration_seconds)
             VALUES (1, 1, 'a.epub', 'epub', 1, 1, 1, 1, 1, 7, 'Book', NULL),
                 (2, 1, 'a.m4b', 'm4b', 1, 1, 1, 1, 1, 7, 'Book', 1000);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

const START: i64 = 1_000_000_000;

/// Keeps each place in `edition` at its second after the start.
async fn keep(pool: &SqlitePool, edition_id: i64, device: &str, places: &[(i64, f64)]) {
    for (second, progression) in places {
        let place = Place {
            user_id: 1,
            edition_id,
            device,
            at_ms: START + second * 1000,
            progression: *progression,
        };
        kept(pool, &place).await.unwrap();
    }
}

/// Every sitting's seconds, and where it began, is and got to, oldest first.
async fn sittings(pool: &SqlitePool) -> Vec<(i64, f64, f64, f64)> {
    sqlx::query_as(
        "SELECT read_ms / 1000, from_progression, progression, furthest FROM reading_history
         ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn reading_counts_page_to_page_and_a_book_left_open_only_so_much() {
    let read = pool().await;
    keep(&read, 1, "tablet", &[(0, 0.1), (60, 0.2), (150, 0.3)]).await;
    assert_eq!(sittings(&read).await, [(150, 0.1, 0.3, 0.3)]);
    // Twenty minutes on one page, then on.
    keep(&read, 1, "tablet", &[(1350, 0.4), (1360, 0.35)]).await;
    assert_eq!(sittings(&read).await, [(460, 0.1, 0.35, 0.4)]);
}

#[tokio::test]
async fn a_device_repeating_its_place_neither_adds_nor_loses_time() {
    let pool = pool().await;
    let places = [(0, 0.1), (60, 0.1), (120, 0.1), (180, 0.2), (600, 0.2)];
    keep(&pool, 1, "tablet", &places).await;
    assert_eq!(sittings(&pool).await, [(180, 0.1, 0.2, 0.2)]);
}

#[tokio::test]
async fn an_audiobook_counts_what_was_heard() {
    let pool = pool().await;
    // Heard for 100 seconds, skipped far ahead, then paused for ten minutes.
    let places = [(0, 0.0), (100, 0.1), (110, 0.5), (710, 0.5), (720, 0.51)];
    keep(&pool, 2, "phone", &places).await;
    let kept = sittings(&pool).await;
    assert_eq!(kept.len(), 1);
    assert!((119..=120).contains(&kept[0].0), "{kept:?}");
}

#[tokio::test]
async fn places_sent_again_or_late_never_count_twice() {
    let pool = pool().await;
    let places = [(0, 0.1), (60, 0.2), (120, 0.3)];
    keep(&pool, 1, "tablet", &places).await;
    keep(&pool, 1, "tablet", &places).await;
    assert_eq!(sittings(&pool).await, [(120, 0.1, 0.3, 0.3)]);
}

#[tokio::test]
async fn a_long_gap_or_another_device_is_another_sitting() {
    let pool = pool().await;
    let later = 61 + APART_MS / 1000;
    keep(&pool, 1, "tablet", &[(0, 0.1), (60, 0.2), (later, 0.3)]).await;
    keep(&pool, 1, "phone", &[(0, 0.2)]).await;
    assert_eq!(
        sittings(&pool).await,
        [(60, 0.1, 0.2, 0.2), (0, 0.3, 0.3, 0.3), (0, 0.2, 0.2, 0.2)]
    );
    // An edition that isn't there keeps nothing.
    keep(&pool, 99, "phone", &[(0, 0.2)]).await;
    assert_eq!(sittings(&pool).await.len(), 3);
}

#[tokio::test]
async fn it_goes_with_the_account() {
    let pool = pool().await;
    keep(&pool, 1, "tablet", &[(0, 0.1)]).await;
    sqlx::query("DELETE FROM users WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(sittings(&pool).await.is_empty());
}

#[tokio::test]
async fn what_was_read_while_its_off_is_never_added_later() {
    let pool = pool().await;
    let turn = async |on: bool, second: i64| {
        crate::own_history::keep(&pool, 1, on, START + second * 1000)
            .await
            .unwrap();
    };
    keep(&pool, 1, "tablet", &[(0, 0.1), (60, 0.2)]).await;
    turn(false, 60).await;
    keep(&pool, 1, "tablet", &[(120, 0.3)]).await;
    turn(true, 200).await;
    // A place from meanwhile, sent only now, and then a page turned since.
    keep(&pool, 1, "tablet", &[(180, 0.35), (210, 0.4), (240, 0.5)]).await;
    assert_eq!(
        sittings(&pool).await,
        [(60, 0.1, 0.2, 0.2), (30, 0.4, 0.5, 0.5)]
    );
}
