use std::sync::{Arc, Mutex};

use super::*;

type Log = Arc<Mutex<Vec<String>>>;

/// A Torznab feed answering every query with `titles`, logging each query.
async fn indexer(titles: &[&str]) -> (String, Log) {
    use axum::extract::{RawQuery, State};
    let log: Log = Arc::default();
    let items: String = titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            format!(
                r#"<item><title>{title}</title><guid>https://tracker.example/t/{i}</guid>
                <link>http://indexer.example/download?apikey=secret-key&amp;id={i}</link>
                <size>5000000</size><torznab:attr name="seeders" value="{}"/></item>"#,
                10 + i
            )
        })
        .collect();
    let feed = format!(
        r#"<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>{items}</channel></rss>"#
    );
    let router = axum::Router::new()
        .fallback(
            |State((feed, log)): State<(String, Log)>, RawQuery(query): RawQuery| async move {
                log.lock().unwrap().push(query.unwrap_or_default());
                feed
            },
        )
        .with_state((feed, log.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, log)
}

async fn add_indexers(pool: &SqlitePool, base: &str, indexers: &[(&str, &str)]) {
    for (n, (name, categories)) in indexers.iter().enumerate() {
        sqlx::query(
            "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, source_id, added_at)
             VALUES (?, ?, 'secret-key', 1, ?, '[]', '[]', 'prowlarr', ?, 0)",
        )
        .bind(name)
        .bind(format!("{base}/{n}/api"))
        .bind(categories)
        .bind(n as i64 + 1)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn want(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO wanted_books (id, kind, title, author, key, language, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 'en', 1, 0),
                    (5, 'audiobook', 'Dune', 'Frank Herbert', 'name:dune', 'en', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, colour, monitored, wants, follow_new,
             added_at) VALUES (7, 'Berserk (Colored)', 'berserk colored', 1, 'colour', 1, 'all', 1, 0);",
    )
    .execute(pool)
    .await
    .unwrap();
}

fn titles(view: &crate::search::SearchView) -> Vec<(&str, bool)> {
    view.releases
        .iter()
        .map(|r| (r.title.as_str(), r.accepted))
        .collect()
}

#[tokio::test]
async fn a_book_is_searched_for_in_its_kinds_categories_and_every_result_kept_with_why() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    let client = torznab::Client::new().unwrap();
    assert_eq!(
        search(&pool, &client, Target::Book(4)).await.unwrap(),
        Err(Refused::NoIndexers)
    );
    let (base, log) = indexer(&[
        "Frank Herbert - Dune (1965) [PDF]",
        "Frank Herbert - Dune [MOBI]",
        "Frank Herbert - Dune Messiah [EPUB]",
        "Frank Herbert - Dune (1965) [EPUB]",
    ])
    .await;
    add_indexers(
        &pool,
        &base,
        &[("Books", "[2000,7000,7020]"), ("Video only", "[2000,5000]")],
    )
    .await;
    let id = search(&pool, &client, Target::Book(4))
        .await
        .unwrap()
        .unwrap();
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(
        (view.wanted_book_id, view.wanted_comic_id, view.profile_id),
        (Some(4), None, None)
    );
    let queried = log.lock().unwrap().clone();
    assert_eq!(queried.len(), 1, "the video-only indexer isn't asked");
    assert!(
        queried[0].contains("cat=7000%2C7020") && queried[0].contains("q=Frank+Herbert+Dune"),
        "{queried:?}"
    );
    assert_eq!(
        view.indexers[1].error.as_deref(),
        Some("it has no ebook categories")
    );
    let mut found = titles(&view);
    found.sort();
    assert_eq!(
        found,
        [
            ("Frank Herbert - Dune (1965) [EPUB]", true),
            ("Frank Herbert - Dune (1965) [PDF]", true),
            ("Frank Herbert - Dune Messiah [EPUB]", false),
            ("Frank Herbert - Dune [MOBI]", false),
        ]
    );
    let shown = serde_json::to_string(&view).unwrap();
    assert!(!shown.contains("secret-key") && !shown.contains("indexer.example"));
    let best: Vec<String> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title)| title)
        .collect();
    assert_eq!(
        best,
        [
            "Frank Herbert - Dune (1965) [EPUB]",
            "Frank Herbert - Dune (1965) [PDF]"
        ]
    );
    // An audiobook is asked for in its own category; no indexer here has it.
    let id = search(&pool, &client, Target::Book(5))
        .await
        .unwrap()
        .unwrap();
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(
        view.indexers[0].error.as_deref(),
        Some("it has no audiobook categories")
    );
    assert_eq!(
        search(&pool, &client, Target::Book(99)).await.unwrap(),
        Err(Refused::NotWanted)
    );
}

#[tokio::test]
async fn a_manga_in_colour_takes_the_coloured_release_with_the_most_wanted_volumes() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    let client = torznab::Client::new().unwrap();
    let (base, log) = indexer(&[
        "Berserk v01-v03 (Digital) cbz",
        "Berserk (Colored) v01 cbz",
        "Berserk (Colored) v01-v02 cbr",
    ])
    .await;
    add_indexers(&pool, &base, &[("Comics", "[7030]")]).await;
    let id = search(&pool, &client, Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let queried = log.lock().unwrap().clone();
    assert!(
        queried[0].contains("cat=7030")
            && queried[0].contains("q=Berserk")
            && !queried[0].contains("Colored"),
        "searched for without its colour words: {queried:?}"
    );
    let best: Vec<String> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title)| title)
        .collect();
    assert_eq!(
        best,
        ["Berserk (Colored) v01-v02 cbr", "Berserk (Colored) v01 cbz"]
    );
    // Downloads are off: nothing is grabbed, and it says why.
    let mut grabbed = Vec::new();
    grab_best(&pool, None, id, &mut grabbed).await.unwrap();
    assert_eq!(grabbed.len(), 1);
    assert_eq!(
        grabbed[0].refused.as_deref(),
        Some("downloads are off (MELETE_DOWNLOADS)")
    );
    // Allowed black and white, it ranks below every coloured release.
    let rules = book_release::Rules {
        colour_fallback: true,
        ..book_release::Rules::default()
    };
    book_release::save(&pool, &rules, 1).await.unwrap();
    let id = search(&pool, &client, Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let best: Vec<String> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title)| title)
        .collect();
    assert_eq!(
        best,
        [
            "Berserk (Colored) v01-v02 cbr",
            "Berserk (Colored) v01 cbz",
            "Berserk v01-v03 (Digital) cbz"
        ]
    );
}

#[tokio::test]
async fn a_download_is_for_one_wanted_title_and_a_books_counts_as_on_its_way() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    assert!(!taken(&pool, Target::Book(4)).await.unwrap());
    sqlx::query(
        "INSERT INTO downloads (infohash, title, wanted_book_id, decision, state, added_at,
             updated_at)
         VALUES ('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Frank Herbert - Dune EPUB', 4, '{}',
             'completed', 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(taken(&pool, Target::Book(4)).await.unwrap());
    assert!(!taken(&pool, Target::Comic(7)).await.unwrap());
    let both = sqlx::query("UPDATE downloads SET wanted_comic_id = 7")
        .execute(&pool)
        .await;
    assert!(
        both.unwrap_err()
            .to_string()
            .contains("a download is for one wanted title")
    );
}
