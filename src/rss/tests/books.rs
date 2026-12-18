use super::*;

#[tokio::test]
async fn looks_out_for_wanted_books_and_comics_in_their_own_categories() {
    let pool = setup().await;
    // Dune and Berserk are missing; two wanted books are both named Emma, by Jane Austen.
    sqlx::raw_sql(
        "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at) VALUES
             (4, 'book', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 0),
             (5, 'book', 'Emma', 'Jane Austen', 'name:jane austen␟emma', 1, 0),
             (6, 'book', 'Emma', 'Austen', 'name:austen␟emma', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
             added_at) VALUES (7, 'Berserk', 'berserk', 1, 1, 'all', 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let feed = indexer(&pool, "[2000,3030,7000,7020,7030]").await;
    let category = |c: u32| format!(r#"<torznab:attr name="category" value="{c}"/>"#);
    let (ebook, comic) = (category(7020), category(7030));
    feed.lock().unwrap().0 = releases(&[
        ("Frank Herbert - Dune (1965) EPUB", ebook.as_str()),
        ("Jane Austen - Emma EPUB", ebook.as_str()),
        ("Berserk v02 (2003) (Digital) CBZ", comic.as_str()),
        // In comics' category, so it isn't looked at for the ebook.
        ("Frank Herbert - Dune (1965) PDF", comic.as_str()),
    ]);
    let (url, fake) = testing::start().await;
    let pipeline = Pipeline {
        deluge: crate::deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
        fetcher: downloads::Fetcher::new().unwrap(),
        seedbox: None,
    };
    let client = torznab::Client::new().unwrap();

    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();

    let asked = feed.lock().unwrap().1.clone();
    assert_eq!(asked.len(), 2, "video and books asked apart: {asked:?}");
    assert!(asked[1].contains("cat=7000%2C7020%2C7030"), "{asked:?}");
    let searched: Vec<(Option<i64>, Option<i64>)> = view
        .searches
        .iter()
        .map(|s| (s.wanted_book_id, s.wanted_comic_id))
        .collect();
    assert_eq!(
        searched,
        [
            (Some(4), None),
            (Some(5), None),
            (Some(6), None),
            (None, Some(7))
        ]
    );
    let mut verdicts = Vec::new();
    for s in &view.searches {
        for r in search::get(&pool, s.search_id)
            .await
            .unwrap()
            .unwrap()
            .releases
        {
            verdicts.push((
                r.title,
                r.accepted,
                r.decision["reasons"][0].as_str().map(str::to_owned),
            ));
        }
    }
    let both = Some("it could be any of 2 wanted books".to_owned());
    assert_eq!(
        verdicts,
        [
            ("Frank Herbert - Dune (1965) EPUB".into(), true, None),
            ("Jane Austen - Emma EPUB".into(), false, both.clone()),
            ("Jane Austen - Emma EPUB".into(), false, both),
            ("Berserk v02 (2003) (Digital) CBZ".into(), true, None),
        ]
    );
    let grabbed: Vec<(&str, bool)> = view
        .grabbed
        .iter()
        .map(|g| (g.title.as_str(), g.download_id.is_some()))
        .collect();
    assert_eq!(
        grabbed,
        [
            ("Frank Herbert - Dune (1965) EPUB", true),
            ("Berserk v02 (2003) (Digital) CBZ", true)
        ]
    );
    assert_eq!(fake.lock().unwrap().torrents.len(), 2);

    // Each release is looked at once, and what's on its way isn't looked out for.
    let again = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    assert!(
        again.searches.is_empty() && again.grabbed.is_empty(),
        "{again:?}"
    );
}
