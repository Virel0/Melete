use super::*;
use crate::open_library::testing;

#[test]
fn redirects_go_only_to_the_covers_server_or_the_internet_archive_over_https() {
    let origin = reqwest::Url::parse("https://covers.openlibrary.org").unwrap();
    let may = |url: &str| may_follow(&reqwest::Url::parse(url).unwrap(), &origin);
    assert!(may("https://covers.openlibrary.org/b/id/1-M.jpg"));
    assert!(may("https://archive.org/download/m_covers_0001/x.jpg"));
    assert!(may("https://ia800100.us.archive.org/view_archive.php?x=1"));
    for refused in [
        "http://archive.org/download/x.jpg",
        "https://archive.org:8443/x.jpg",
        "https://notarchive.org/x.jpg",
        "https://archive.org.example/x.jpg",
        "https://example.com/x.jpg",
        "http://covers.openlibrary.org/b/id/1-M.jpg",
    ] {
        assert!(!may(refused), "{refused}");
    }
}

#[tokio::test]
async fn a_cover_is_fetched_once_and_kept_and_one_open_library_lacks_is_not_asked_again() {
    let (client, log) = testing::start().await;
    let dir = tempfile::tempdir().unwrap();
    let covers = |log: &testing::Log| {
        log.lock()
            .unwrap()
            .iter()
            .filter_map(|q| q.get("cover").cloned())
            .collect::<Vec<_>>()
    };
    let found = cover(dir.path(), Some(&client), 1234).await.unwrap();
    assert_eq!(found.as_deref(), Some(testing::COVER));
    assert_eq!(content_type(testing::COVER), "image/png");
    assert_eq!(log.lock().unwrap()[0]["default"], "false");
    // Kept: served again without asking, even with Open Library off.
    assert_eq!(
        cover(dir.path(), None, 1234).await.unwrap().as_deref(),
        Some(testing::COVER)
    );
    cover(dir.path(), Some(&client), 1234).await.unwrap();
    assert_eq!(covers(&log), ["1234-M.jpg"]);

    // None there: believed for a while.
    assert_eq!(cover(dir.path(), Some(&client), 7).await.unwrap(), None);
    assert_eq!(cover(dir.path(), Some(&client), 7).await.unwrap(), None);
    assert_eq!(covers(&log), ["1234-M.jpg", "7-M.jpg"]);

    // Open Library off: nothing is asked for a cover not kept.
    assert_eq!(cover(dir.path(), None, 8).await.unwrap(), None);
    assert_eq!(covers(&log).len(), 2);
}

#[tokio::test]
async fn a_cover_sent_off_to_another_host_is_refused_and_nothing_is_kept() {
    let (client, _) = testing::start().await;
    let dir = tempfile::tempdir().unwrap();
    let err = cover(dir.path(), Some(&client), 666).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("Open Library's covers"),
        "{err:#}"
    );
    assert!(
        std::fs::read_dir(dir.path()).unwrap().next().is_none(),
        "nothing kept, so it's asked again later"
    );
}

#[tokio::test]
async fn a_search_keeps_each_works_cover_id() {
    let pool = crate::db::open_in_memory().await;
    let (client, _) = testing::start().await;
    let found = client.search_with_covers("Dune", None).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, Some(1234));
    let works: Vec<super::super::Work> = found.iter().map(|(w, _)| w.clone()).collect();
    super::super::keep(&pool, &works, 0).await.unwrap();
    super::super::keep_covers(&pool, &[("OL893415W", Some(1234))])
        .await
        .unwrap();
    let kept: Option<i64> =
        sqlx::query_scalar("SELECT cover_id FROM open_library_works WHERE id = 'OL893415W'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, Some(1234));
}
