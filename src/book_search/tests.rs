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
        search(&pool, &client, None, Target::Book(4)).await.unwrap(),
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
    let id = search(&pool, &client, None, Target::Book(4))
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
        .map(|(_, title, _)| title)
        .collect();
    assert_eq!(
        best,
        [
            "Frank Herbert - Dune (1965) [EPUB]",
            "Frank Herbert - Dune (1965) [PDF]"
        ]
    );
    // An audiobook is asked for in its own category; no indexer here has it.
    let id = search(&pool, &client, None, Target::Book(5))
        .await
        .unwrap()
        .unwrap();
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(
        view.indexers[0].error.as_deref(),
        Some("it has no audiobook categories")
    );
    assert_eq!(
        search(&pool, &client, None, Target::Book(99))
            .await
            .unwrap(),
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
    let id = search(&pool, &client, None, Target::Comic(7))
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
        .map(|(_, title, _)| title)
        .collect();
    assert_eq!(
        best,
        ["Berserk (Colored) v01-v02 cbr", "Berserk (Colored) v01 cbz"]
    );
    // Downloads are off: nothing is grabbed, and it says why.
    let mut grabbed = Vec::new();
    grab_best(
        &pool,
        &Sources {
            slskd: None,
            pipeline: None,
        },
        id,
        &mut grabbed,
    )
    .await
    .unwrap();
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
    let id = search(&pool, &client, None, Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let best: Vec<String> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title, _)| title)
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
async fn a_followed_comics_new_volume_is_taken_in_the_search_that_first_shows_it() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    // Volume 1 asked for, and new ones; MangaUpdates isn't asked.
    sqlx::raw_sql(
        "UPDATE wanted_comics SET wants = 'listed' WHERE id = 7;
         INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES (7, '1', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let client = torznab::Client::new().unwrap();
    let (base, _) = indexer(&["Berserk (Colored) v40 cbz"]).await;
    add_indexers(&pool, &base, &[("Comics", "[7030]")]).await;
    let id = search(&pool, &client, None, Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(
        titles(&view),
        [("Berserk (Colored) v40 cbz", false)],
        "out when it was asked for, so not new"
    );
    let (base, _) = indexer(&["Berserk (Colored) v41 cbz"]).await;
    sqlx::query("UPDATE indexers SET url = ?")
        .bind(format!("{base}/0/api"))
        .execute(&pool)
        .await
        .unwrap();
    let id = search(&pool, &client, None, Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(titles(&view), [("Berserk (Colored) v41 cbz", true)]);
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

#[tokio::test]
async fn an_ebook_is_searched_for_on_soulseek_too_and_the_best_grabbed_from_either() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    let client = torznab::Client::new().unwrap();
    let answer = serde_json::json!([{
        "username": "alice", "hasFreeUploadSlot": true, "queueLength": 0, "uploadSpeed": 100,
        "files": [
            { "filename": "@@b\\Frank Herbert\\Dune.epub", "size": 900 },
            { "filename": "@@b\\Frank Herbert\\Dune.pdf", "size": 800 },
        ],
    }]);
    let (slskd, seen) = crate::slskd::testing::start(answer, 1).await;
    // No indexers: Soulseek alone is asked.
    let id = search(&pool, &client, Some(&slskd), Target::Book(4))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(seen.lock().unwrap().texts, ["Frank Herbert Dune"]);
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(view.wanted_book_id, Some(4));
    assert_eq!(view.soulseek.as_ref().map(|o| o.results), Some(2));
    assert_eq!(
        titles(&view),
        [
            ("Frank Herbert - Dune.epub", true),
            ("Frank Herbert - Dune.pdf", true)
        ]
    );
    assert!(view.releases.iter().all(|r| r.source == "soulseek"));
    let best: Vec<(String, Option<String>)> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title, user)| (title, user))
        .collect();
    assert_eq!(
        best,
        [
            ("Frank Herbert - Dune.epub".into(), Some("alice".into())),
            ("Frank Herbert - Dune.pdf".into(), Some("alice".into()))
        ],
        "EPUB ranks over PDF"
    );

    // Downloads (Deluge) off: the Soulseek result is still fetched, through slskd.
    let sources = Sources {
        slskd: Some(std::sync::Arc::new(slskd)),
        pipeline: None,
    };
    let mut grabbed = Vec::new();
    grab_best(&pool, &sources, id, &mut grabbed).await.unwrap();
    let download = grabbed[0].download_id.expect("grabbed through slskd");
    let row: (String, Option<i64>, String) = sqlx::query_as(
        "SELECT source, wanted_book_id, json_extract(soulseek, '$.parts[0].files[0].filename')
         FROM downloads WHERE id = ?",
    )
    .bind(download)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            "soulseek".into(),
            Some(4),
            "@@b\\Frank Herbert\\Dune.epub".into()
        )
    );
    assert!(taken(&pool, Target::Book(4)).await.unwrap());

    // A comic is asked for on Soulseek too, by its series without its colour words.
    let (slskd, seen) = crate::slskd::testing::start(serde_json::json!([]), 1).await;
    let id = search(&pool, &client, Some(&slskd), Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(seen.lock().unwrap().texts, ["Berserk"]);
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(view.soulseek.as_ref().map(|o| o.results), Some(0));
}

/// A fake slskd sharing `files` (path, size) as alice.
async fn alice_shares(files: &[(&str, i64)]) -> crate::slskd::Client {
    let files: Vec<serde_json::Value> = files
        .iter()
        .map(|(path, size)| serde_json::json!({ "filename": path, "size": size }))
        .collect();
    let answer = serde_json::json!([{
        "username": "alice", "hasFreeUploadSlot": true, "queueLength": 0, "uploadSpeed": 100,
        "files": files,
    }]);
    crate::slskd::testing::start(answer, 1).await.0
}

#[tokio::test]
async fn a_comics_soulseek_folder_is_grabbed_whole_and_a_later_volume_of_it_on_its_own() {
    let pool = crate::db::open_in_memory().await;
    want(&pool).await;
    let client = torznab::Client::new().unwrap();
    let slskd = alice_shares(&[
        ("@@m\\Berserk (Colored)\\Berserk (Colored) v01.cbz", 100),
        ("@@m\\Berserk (Colored)\\Berserk (Colored) v02.cbz", 100),
        ("@@m\\Berserk (Colored)\\Berserk v03.cbz", 100),
    ])
    .await;
    let id = search(&pool, &client, Some(&slskd), Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let best: Vec<String> = best_first(&pool, id)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, title, _)| title)
        .collect();
    assert_eq!(
        best,
        [
            "Berserk (Colored) (volumes 1, 2, 3)",
            "Berserk (Colored) v01.cbz",
            "Berserk (Colored) v02.cbz",
            "Berserk (Colored) - Berserk v03.cbz"
        ],
        "the folder of its volumes first; a file is coloured by its folder's name too"
    );
    let sources = Sources {
        slskd: Some(Arc::new(slskd)),
        pipeline: None,
    };
    let mut grabbed = Vec::new();
    grab_best(&pool, &sources, id, &mut grabbed).await.unwrap();
    let first = grabbed[0].download_id.expect("grabbed through slskd");
    let files: (Option<i64>, i64) = sqlx::query_as(
        "SELECT wanted_comic_id, json_array_length(soulseek, '$.parts[0].files')
         FROM downloads WHERE id = ?",
    )
    .bind(first)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(files, (Some(7), 3));
    assert!(taken(&pool, Target::Comic(7)).await.unwrap());

    // Once those are home, a later volume from the same folder is a download of its own.
    sqlx::query("UPDATE downloads SET state = 'imported' WHERE id = ?")
        .bind(first)
        .execute(&pool)
        .await
        .unwrap();
    let slskd = alice_shares(&[("@@m\\Berserk (Colored)\\Berserk (Colored) v04.cbz", 100)]).await;
    let id = search(&pool, &client, Some(&slskd), Target::Comic(7))
        .await
        .unwrap()
        .unwrap();
    let sources = Sources {
        slskd: Some(Arc::new(slskd)),
        pipeline: None,
    };
    let mut grabbed = Vec::new();
    grab_best(&pool, &sources, id, &mut grabbed).await.unwrap();
    assert_eq!(grabbed.len(), 1);
    assert!(
        grabbed[0].download_id.is_some(),
        "not refused as the folder's earlier download: {:?}",
        grabbed[0].refused
    );
}

#[tokio::test]
async fn nyaa_is_asked_for_a_light_novel_by_its_title_and_the_volume_picked_by_name() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO wanted_books (id, kind, title, author, key, language, monitored, added_at)
         VALUES (4, 'book', 'Salt Kingdom, Vol. 5 (light novel)', 'Rin Asakura', 'name:salt5',
             'en', 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (base, log) = indexer(&[
        "[Group] Salt Kingdom Vol. 4 (Light Novel) [EPUB]",
        "[Group] Salt Kingdom Vol. 5 (Light Novel) [EPUB]",
        "Salt Kingdom v05 (Digital) (Group)",
    ])
    .await;
    sqlx::query(
        "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
             tv_search_params, source, kind, added_at)
         VALUES ('Nyaa', ?, '', 1, '[2000,5070,7020,7030]', '[]', '[]', 'melete', 'nyaa', 0)",
    )
    .bind(&base)
    .execute(&pool)
    .await
    .unwrap();
    let client = torznab::Client::new().unwrap();
    let id = search(&pool, &client, None, Target::Book(4))
        .await
        .unwrap()
        .unwrap();
    let asked = log.lock().unwrap().clone();
    assert_eq!(asked, ["page=rss&c=3_1&f=0&q=salt+kingdom"]);
    let view = crate::search::get(&pool, id).await.unwrap().unwrap();
    let taken: Vec<&str> = view
        .releases
        .iter()
        .filter(|r| r.accepted)
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(taken, ["[Group] Salt Kingdom Vol. 5 (Light Novel) [EPUB]"]);
}
