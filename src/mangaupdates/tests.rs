use super::*;

#[tokio::test]
async fn a_search_gives_series_with_a_title() {
    let (client, log) = testing::start().await;
    let found = client.search("Berserk").await.unwrap();
    assert_eq!(
        found,
        vec![Found {
            id: 1,
            title: "Berserk".into(),
            kind: Some("Manga".into()),
            year: Some(1989),
        }]
    );
    assert_eq!(log.lock().unwrap().as_slice(), ["search Berserk"]);
}

#[tokio::test]
async fn a_series_page_gives_its_volumes_whether_its_complete_and_its_coloured_edition() {
    let (client, _) = testing::start().await;
    assert_eq!(
        client.details(1).await.unwrap(),
        Details {
            id: 1,
            title: "Berserk".into(),
            volumes: Some(41),
            complete: false,
            coloured: Some((2, "Berserk (Colored)".into())),
        }
    );
    let short = client.details(3).await.unwrap();
    assert_eq!(
        (short.volumes, short.complete, short.coloured),
        (Some(2), true, None)
    );
    assert!(client.details(7).await.is_err());
}

#[tokio::test]
async fn a_coloured_edition_listed_only_as_a_spin_off_is_found() {
    let (client, _) = testing::start().await;
    let details = client.details(5).await.unwrap();
    assert_eq!(
        details.coloured,
        Some((6, "Maken-ki! - Full Color".into())),
        "a coloured prequel isn't the series' coloured edition"
    );
}

#[test]
fn a_status_says_how_many_volumes() {
    assert_eq!(volumes("41 Volumes (Ongoing)"), Some(41));
    assert_eq!(volumes("1 Volume (Complete)"), Some(1));
    assert_eq!(volumes("Ongoing\n3 volumes"), Some(3));
    assert_eq!(volumes("120 Chapters (Ongoing)"), None);
    assert_eq!(volumes(""), None);
}

#[tokio::test]
async fn a_series_page_is_read_once_a_week_at_most_and_series_nothing_names_are_forgotten() {
    let pool = crate::db::open_in_memory().await;
    let (client, log) = testing::start().await;
    let found = client.search("Berserk").await.unwrap();
    keep_found(&pool, &found, 0).await.unwrap();
    refresh(&pool, &client, 1, 10).await.unwrap();
    refresh(&pool, &client, 1, 10 + DETAILS_FOR - 1)
        .await
        .unwrap();
    assert_eq!(log.lock().unwrap().len(), 2, "searched once, read once");
    let berserk = kept(&pool, 1).await.unwrap().unwrap();
    assert_eq!(
        (
            berserk.volumes,
            berserk.complete,
            berserk.coloured_id,
            berserk.details_at
        ),
        (Some(41), Some(false), Some(2), Some(10))
    );
    // Its coloured edition is kept as a series of its own.
    assert_eq!(
        kept(&pool, 2).await.unwrap().unwrap().title,
        "Berserk (Colored)"
    );
    // Not kept, so not looked up.
    refresh(&pool, &client, 3, 10).await.unwrap();
    assert_eq!(log.lock().unwrap().len(), 2);

    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    sqlx::query(
        "INSERT INTO requests (user_id, kind, title, manga, mu_series_id, state, created_at)
         VALUES (?, 'comic', 'Berserk', 1, 1, 'requested', 0)",
    )
    .bind(alice.id)
    .execute(&pool)
    .await
    .unwrap();
    keep_found(&pool, &[], KEPT_FOR + 1).await.unwrap();
    assert!(
        kept(&pool, 1).await.unwrap().is_some(),
        "a request names it"
    );
    assert_eq!(kept(&pool, 2).await.unwrap(), None);
}
