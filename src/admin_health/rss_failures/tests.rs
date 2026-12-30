use super::*;
use crate::db;

/// The indexers area's findings with their level and message.
async fn indexer_findings(pool: &SqlitePool) -> Vec<(Level, &'static str, String)> {
    let health = check(pool).await.unwrap();
    let area = health.areas.iter().find(|a| a.area == "indexers").unwrap();
    area.findings
        .iter()
        .map(|f| (f.level, f.code, f.message.clone()))
        .collect()
}

/// An RSS sync at `at` where the indexer `nyaa`, called Nyaa, answered with `error`, or answered.
async fn sync(pool: &SqlitePool, at: i64, nyaa: i64, error: Option<&str>) {
    let asked = serde_json::json!([
        { "indexer_id": nyaa, "name": "Nyaa", "results": 0, "error": error },
    ]);
    sqlx::query(
        "INSERT INTO rss_syncs (synced_at, indexers, new_releases, grabbed) VALUES (?, ?, 0, '[]')",
    )
    .bind(at)
    .bind(asked.to_string())
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn an_indexer_at_its_limit_is_a_note_until_it_says_so_three_syncs_running() {
    let pool = db::open_in_memory().await;
    let nyaa = crate::indexers::add_preset(&pool, "nyaa")
        .await
        .unwrap()
        .unwrap();
    let limited =
        "the indexer answered 429 (too many requests); it isn't asked again for 10 minutes";
    let resting = "not asked: the indexer answered 429 (too many requests) a short while ago; \
                   it's asked again in 4 minutes";
    let note = |error: &str| {
        (
            Level::Note,
            "indexer_limited",
            format!("Nyaa is limiting requests (latest RSS sync): {error}"),
        )
    };

    // Once: a note, not a failure.
    sync(&pool, 10, nyaa, Some(limited)).await;
    assert_eq!(indexer_findings(&pool).await, [note(limited)]);
    // Twice, resting the second time: still a note.
    sync(&pool, 20, nyaa, Some(resting)).await;
    assert_eq!(indexer_findings(&pool).await, [note(resting)]);
    // A third time running: a problem, saying what may be behind it.
    sync(&pool, 30, nyaa, Some(limited)).await;
    assert_eq!(
        indexer_findings(&pool).await,
        [(
            Level::Problem,
            "indexer_limited",
            format!(
                "Nyaa has said it's at its limit in each of the last 3 RSS syncs: {limited}. \
                 Something else may be asking it often from the same address, such as a VPN \
                 others use too."
            ),
        )]
    );
    // It answers: nothing to say. Limited again after that: a note again.
    sync(&pool, 40, nyaa, None).await;
    assert_eq!(indexer_findings(&pool).await, []);
    sync(&pool, 50, nyaa, Some(limited)).await;
    assert_eq!(indexer_findings(&pool).await, [note(limited)]);
    // Any other failure is still a failure, at once.
    sync(&pool, 60, nyaa, Some("the indexer answered 503")).await;
    assert_eq!(
        indexer_findings(&pool).await,
        [(
            Level::Problem,
            "indexer_failed",
            "Nyaa failed in the latest RSS sync: the indexer answered 503".to_owned(),
        )]
    );
}

#[tokio::test]
async fn a_tracker_that_has_closed_is_a_note_saying_it_can_be_removed() {
    let pool = db::open_in_memory().await;
    let tosho = crate::indexers::add_preset(&pool, "animetosho")
        .await
        .unwrap()
        .unwrap();
    sync(&pool, 10, tosho, Some("a web page: Feed disabled")).await;
    assert_eq!(
        indexer_findings(&pool).await,
        [(
            Level::Note,
            "indexer_closed",
            "Nyaa has closed, so nothing will be found there again. You can remove it.".to_owned(),
        )]
    );
    // Should it ever answer again, there's nothing to say.
    sync(&pool, 20, tosho, None).await;
    assert_eq!(indexer_findings(&pool).await, []);
    // One an admin added themselves is only failing, whatever its address.
    sqlx::query("UPDATE indexers SET source = 'prowlarr', source_id = 1")
        .execute(&pool)
        .await
        .unwrap();
    sync(&pool, 30, tosho, Some("a web page: Feed disabled")).await;
    assert_eq!(indexer_findings(&pool).await[0].1, "indexer_failed");
}
