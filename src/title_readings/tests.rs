use std::sync::Mutex;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::{Value, json};

use super::*;

/// A library of four albums: a Japanese one whose artist's name is in kana, one in Chinese
/// alone, a Japanese artist whose name and album title have no kana but one track has, and one
/// in English.
async fn library() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', '/path/to/music');
         INSERT INTO music_artists (id, key, name) VALUES
             (1, 'name:kitani', 'キタニタツヤ'), (2, 'name:faye', '王菲'),
             (3, 'name:yonezu', '米津玄師'), (4, 'name:radiohead', 'Radiohead');
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation) VALUES
             (1, 1, 'k1', '青のすみか', 1, 'キタニタツヤ', 'a/1', 1),
             (2, 1, 'k2', '天空', 2, '王菲', 'a/2', 1),
             (3, 1, 'k3', 'STRAY SHEEP', 3, '米津玄師', 'a/3', 1),
             (4, 1, 'k4', 'OK Computer', 4, 'Radiohead', 'a/4', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist) VALUES
             (1, 1, 'a/1/01.flac', 1, 1, 1, 1, 1, 1, '青のすみか', 'キタニタツヤ'),
             (2, 1, 'a/1/02.flac', 1, 1, 1, 1, 1, 1, '残響', 'キタニタツヤ'),
             (3, 1, 'a/2/01.flac', 1, 1, 1, 1, 2, 1, '红豆', '王菲'),
             (4, 1, 'a/3/01.flac', 1, 1, 1, 1, 3, 1, '感電', '米津玄師'),
             (5, 1, 'a/3/02.flac', 1, 1, 1, 1, 3, 1, 'カナリヤ', NULL),
             (6, 1, 'a/4/01.flac', 1, 1, 1, 1, 4, 1, 'Airbag', 'Radiohead');",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn column(pool: &SqlitePool, sql: &str) -> Option<String> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[test]
fn readings_are_titles_in_latin_letters() {
    assert_eq!(reading(Some("青のすみか"), true), "Ao no Sumika");
    assert_eq!(reading(Some("残響"), true), "Zankyou");
    assert_eq!(reading(Some("君の名は"), true), "Kimi no Na wa");
    assert_eq!(
        reading(Some("I love you 君が好き"), true),
        "I love you Kimi ga Suki",
        "words already in Latin letters keep their case"
    );
    assert_eq!(reading(Some("사랑해"), false), "Saranghae");
    assert_eq!(reading(Some("Катюша"), false), "Katyusha");
    assert_eq!(reading(Some("Lemon"), true), "", "nothing to read");
    assert_eq!(reading(Some("红豆"), false), "", "Chinese alone isn't read");
    assert_eq!(reading(None, true), "");
}

#[test]
fn only_scripts_other_than_latin_are_sent_to_translate() {
    for text in ["青のすみか", "사랑해", "Ελλάδα", "Катюша", "Lemon 歌"] {
        assert!(non_latin(text), "{text}");
    }
    for text in [
        "Lemon",
        "Café Tacvba",
        "Sigur Rós",
        "Ｌｅｍｏｎ",
        "1999",
        "",
        "!?",
    ] {
        assert!(!non_latin(text), "{text}");
    }
}

#[tokio::test]
async fn kanji_are_read_as_japanese_only_beside_kana() {
    let pool = library().await;
    assert!(fill(&pool).await.unwrap() > 0);
    let track = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (String, String)>(
                "SELECT title_reading, artist_reading FROM music_tracks WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(track(1).await.0, "Ao no Sumika");
    assert_eq!(
        track(2).await.0,
        "Zankyou",
        "a kanji-only title by an artist whose name has kana"
    );
    assert!(!track(2).await.1.is_empty());
    assert_eq!(track(3).await, (String::new(), String::new()), "Chinese");
    assert_eq!(
        track(4).await,
        (String::new(), String::new()),
        "nothing on this track has kana"
    );
    assert_eq!(track(5).await, ("Kanariya".to_owned(), String::new()));
    assert_eq!(track(6).await, (String::new(), String::new()), "English");
    // An album and an artist are read with their tracks beside them.
    let yonezu = column(&pool, "SELECT name_reading FROM music_artists WHERE id = 3").await;
    assert!(yonezu.is_some_and(|r| !r.is_empty()));
    let album = column(
        &pool,
        "SELECT artist_reading FROM music_albums WHERE id = 3",
    )
    .await;
    assert!(album.is_some_and(|r| !r.is_empty()));
    assert_eq!(
        column(&pool, "SELECT title_reading FROM music_albums WHERE id = 2").await,
        Some(String::new())
    );
    assert_eq!(fill(&pool).await.unwrap(), 0, "nothing left to do");

    // A track with kana joining the Chinese album makes its title readable.
    sqlx::query(
        "INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist)
         VALUES (7, 1, 'a/2/02.flac', 1, 1, 2, 2, 2, 1, 'さよなら', '王菲')",
    )
    .execute(&pool)
    .await
    .unwrap();
    fill(&pool).await.unwrap();
    assert_eq!(
        column(&pool, "SELECT title_reading FROM music_albums WHERE id = 2").await,
        Some("Tenkuu".to_owned())
    );
}

#[tokio::test]
async fn changed_text_is_read_again_and_turned_off_cleared() {
    let pool = library().await;
    fill(&pool).await.unwrap();
    let key = || column(&pool, "SELECT reading_key FROM music_tracks WHERE id = 1");
    assert!(
        key().await.unwrap().contains("aonosumika"),
        "folded for search"
    );
    sqlx::query("UPDATE music_tracks SET title = '残響' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        column(&pool, "SELECT title_reading FROM music_tracks WHERE id = 1").await,
        None,
        "a changed title clears its reading"
    );
    fill(&pool).await.unwrap();
    assert_eq!(
        column(&pool, "SELECT title_reading FROM music_tracks WHERE id = 1").await,
        Some("Zankyou".to_owned())
    );
    assert!(key().await.unwrap().contains("zankyou"));
    // An album's new title reads its tracks again too, in their new context.
    sqlx::query("UPDATE music_albums SET title = 'Blue' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        column(&pool, "SELECT title_reading FROM music_tracks WHERE id = 2").await,
        None
    );

    assert!(forget(&pool).await.unwrap() > 0);
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM music_tracks
         WHERE title_reading IS NOT NULL OR artist_reading IS NOT NULL OR reading_key <> ''",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0, "nothing left to show or find");
}

/// Each translate request's body, in order.
type Log = Arc<Mutex<Vec<Value>>>;

/// A fake LibreTranslate: each text in English from `english`, any other as it is; while
/// `failing` holds a text, a request for it is refused as busy.
async fn fake(
    english: &'static [(&'static str, &'static str)],
    failing: Arc<Mutex<Vec<String>>>,
) -> (String, Log) {
    let log: Log = Arc::default();
    let router = axum::Router::new()
        .route(
            "/translate",
            axum::routing::post(
                move |State((log, failing)): State<(Log, Arc<Mutex<Vec<String>>>)>,
                      Json(body): Json<Value>| async move {
                    log.lock().unwrap().push(body.clone());
                    let lines: Vec<String> = body["q"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|l| l.as_str().unwrap().to_owned())
                        .collect();
                    if lines.iter().any(|l| failing.lock().unwrap().contains(l)) {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({ "error": "busy" })),
                        )
                            .into_response();
                    }
                    let translated: Vec<String> = lines
                        .iter()
                        .map(|l| {
                            english
                                .iter()
                                .find(|(from, _)| from == l)
                                .map_or(l.clone(), |(_, to)| (*to).to_owned())
                        })
                        .collect();
                    Json(json!({ "translatedText": translated })).into_response()
                },
            ),
        )
        .with_state((log.clone(), failing));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, log)
}

const ENGLISH: &[(&str, &str)] = &[
    ("青のすみか", "Where Our Blue Is"),
    ("残響", "Reverberation"),
    ("天空", "Sky"),
    ("红豆", "Red Beans"),
];

fn sent(log: &Log) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .map(|body| {
            assert_eq!(body["source"], "auto");
            assert_eq!(body["target"], "en");
            assert_eq!(body["q"].as_array().unwrap().len(), 1, "one text a request");
            body["q"][0].as_str().unwrap().to_owned()
        })
        .collect()
}

#[tokio::test]
async fn only_text_in_other_scripts_is_sent_each_once() {
    let pool = library().await;
    let (base, log) = fake(ENGLISH, Arc::default()).await;
    let client = libretranslate::Client::new(&base, None).unwrap();
    let report = translate_pending_now(&pool, &client, 100).await;
    assert_eq!(report.failed, 0);
    let mut texts = sent(&log);
    texts.sort();
    let mut expected = vec![
        "青のすみか",
        "キタニタツヤ",
        "残響",
        "红豆",
        "王菲",
        "天空",
        "感電",
        "米津玄師",
        "カナリヤ",
    ];
    expected.sort_unstable();
    assert_eq!(
        texts, expected,
        "a name on many rows goes once, Latin text never"
    );
    let english: Vec<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT title_english, artist_english FROM music_tracks ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(english[0].0.as_deref(), Some("Where Our Blue Is"));
    assert_eq!(
        english[0].1.as_deref(),
        Some(""),
        "an answer that's the text back adds nothing"
    );
    assert_eq!(
        english[5],
        (Some(String::new()), Some(String::new())),
        "Latin"
    );
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_albums WHERE id = 2").await,
        Some("Sky".to_owned())
    );
    let key = column(&pool, "SELECT reading_key FROM music_tracks WHERE id = 1").await;
    assert!(key.unwrap().contains("whereourblueis"), "found by search");

    // Nothing more to send; a changed title is sent afresh.
    let before = log.lock().unwrap().len();
    translate_pending_now(&pool, &client, 200).await;
    assert_eq!(log.lock().unwrap().len(), before);
    sqlx::query("UPDATE music_tracks SET title = '天空' WHERE id = 6")
        .execute(&pool)
        .await
        .unwrap();
    translate_pending_now(&pool, &client, 300).await;
    assert_eq!(
        log.lock().unwrap().len(),
        before,
        "known already: none sent"
    );
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_tracks WHERE id = 6").await,
        Some("Sky".to_owned())
    );
    sqlx::query("UPDATE music_tracks SET title = '红豆 2' WHERE id = 6")
        .execute(&pool)
        .await
        .unwrap();
    translate_pending_now(&pool, &client, 400).await;
    assert_eq!(sent(&log).last().map(String::as_str), Some("红豆 2"));
}

async fn translate_pending_now(
    pool: &SqlitePool,
    client: &libretranslate::Client,
    now: i64,
) -> translating::Report {
    translating::translate_pending(pool, client, Duration::ZERO, now)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_failure_is_tried_again_later_not_at_once() {
    let pool = library().await;
    let failing: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec!["天空".to_owned()]));
    let (base, log) = fake(ENGLISH, failing.clone()).await;
    let client = libretranslate::Client::new(&base, None).unwrap();
    let mut failures = 0;
    let mut now = 1000;
    // Each run stops at its failure; the others go through over the runs.
    for _ in 0..12 {
        failures += translate_pending_now(&pool, &client, now).await.failed;
    }
    assert_eq!(failures, 1, "tried once, and not again before its time");
    let retry: Option<i64> =
        sqlx::query_scalar("SELECT retry_at FROM music_title_translations WHERE source = '天空'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(retry, Some(now + 3600));
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_albums WHERE id = 2").await,
        None,
        "not done yet"
    );
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_tracks WHERE id = 1").await,
        Some("Where Our Blue Is".to_owned())
    );
    // Failing again waits twice as long.
    now += 3600;
    assert_eq!(translate_pending_now(&pool, &client, now).await.failed, 1);
    let retry: Option<i64> =
        sqlx::query_scalar("SELECT retry_at FROM music_title_translations WHERE source = '天空'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(retry, Some(now + 7200));
    failing.lock().unwrap().clear();
    let sent_before = log.lock().unwrap().len();
    translate_pending_now(&pool, &client, now + 7199).await;
    assert_eq!(log.lock().unwrap().len(), sent_before);
    translate_pending_now(&pool, &client, now + 7200).await;
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_albums WHERE id = 2").await,
        Some("Sky".to_owned())
    );
}

#[tokio::test]
async fn turned_off_english_is_cleared_and_kept_for_later() {
    let pool = library().await;
    let (base, log) = fake(ENGLISH, Arc::default()).await;
    let client = libretranslate::Client::new(&base, None).unwrap();
    translate_pending_now(&pool, &client, 100).await;
    let sent = log.lock().unwrap().len();
    assert!(translating::forget(&pool).await.unwrap() > 0);
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_tracks WHERE id = 1").await,
        None
    );
    let key = column(&pool, "SELECT reading_key FROM music_tracks WHERE id = 1").await;
    assert_eq!(key.as_deref(), Some(""), "nothing to find it by");
    // On again: filled in from what LibreTranslate answered, nothing sent again.
    translate_pending_now(&pool, &client, 200).await;
    assert_eq!(log.lock().unwrap().len(), sent);
    assert_eq!(
        column(&pool, "SELECT title_english FROM music_tracks WHERE id = 1").await,
        Some("Where Our Blue Is".to_owned())
    );
}

#[test]
fn translation_needs_its_switch_and_libretranslate() {
    let setup = |pairs: &[(&str, &str)]| {
        let config = crate::config::Config::from_env_and(|k| {
            pairs
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string())
        })
        .unwrap();
        Setup::of(&config).unwrap()
    };
    let url = ("MELETE_LIBRETRANSLATE_URL", "http://libretranslate:5000");
    let on = ("MELETE_TITLE_TRANSLATION", "on");
    assert!(setup(&[url, on]).translator.is_some());
    assert!(setup(&[url]).translator.is_none(), "off by default");
    assert!(
        setup(&[on]).translator.is_none(),
        "LibreTranslate isn't set up"
    );
    assert!(!setup(&[]).readings);
    assert!(setup(&[("MELETE_TITLE_READINGS", "on")]).readings);
}
