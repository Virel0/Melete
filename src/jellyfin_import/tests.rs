use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::IntoResponse;
use serde_json::json;

use super::reading::unix_seconds;
use super::*;
use crate::config::Secret;
use crate::jellyfin::testing::KEY;

const ALICE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BOB: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SHOW: &str = "50505050505050505050505050505050";
/// 2024-05-03T21:14:07Z.
const LAST_PLAYED: i64 = 1_714_770_847;

fn ticks(seconds: i64) -> i64 {
    seconds * 10_000_000
}

/// Alice's items as Jellyfin lists them; Bob has none.
fn alices_items() -> Vec<Value> {
    let data = |played: bool, count: i64, position: i64, favourite: bool| {
        json!({ "Played": played, "PlayCount": count,
                "PlaybackPositionTicks": ticks(position), "IsFavorite": favourite,
                "LastPlayedDate": "2024-05-03T21:14:07.1234567Z" })
    };
    let episode = |season: i64, number: i64, d: Value| {
        json!({ "Id": format!("e{season}{number:030}"), "Type": "Episode",
                "Name": format!("Episode {number}"), "SeriesId": "50505050-5050-5050-5050-505050505050",
                "ParentIndexNumber": season, "IndexNumber": number,
                "ProviderIds": { "Tmdb": "777" }, "RunTimeTicks": ticks(2_700), "UserData": d })
    };
    vec![
        json!({ "Id": "11111111111111111111111111111111", "Type": "Movie", "Name": "Heat",
                "ProductionYear": 1995, "ProviderIds": { "Tmdb": "100", "Imdb": "tt0113277" },
                "RunTimeTicks": ticks(10_200), "UserData": data(true, 2, 0, true) }),
        json!({ "Id": "22222222222222222222222222222222", "Type": "Movie", "Name": "Ronin",
                "ProductionYear": 1998, "ProviderIds": { "Tmdb": "200" },
                "RunTimeTicks": ticks(7_300), "UserData": data(false, 0, 1_200, false) }),
        json!({ "Id": "33333333333333333333333333333333", "Type": "Movie", "Name": "Thief",
                "ProductionYear": 1981, "ProviderIds": { "Tmdb": "300" },
                "UserData": data(true, 1, 0, false) }),
        // Named as a title here, but with no TMDB id it isn't taken.
        json!({ "Id": "44444444444444444444444444444444", "Type": "Movie", "Name": "Ronin",
                "ProductionYear": 1998, "ProviderIds": {}, "UserData": data(true, 1, 0, false) }),
        // Nothing done with it.
        json!({ "Id": "55555555555555555555555555555555", "Type": "Movie", "Name": "Drive",
                "ProviderIds": { "Tmdb": "400" }, "UserData": data(false, 0, 0, false) }),
        json!({ "Id": SHOW, "Type": "Series", "Name": "The Show",
                "ProviderIds": { "Tmdb": "900" }, "UserData": data(false, 0, 0, true) }),
        episode(1, 1, data(true, 1, 0, false)),
        // Held, with episode 2, by one file.
        episode(1, 3, data(true, 1, 0, false)),
        episode(1, 4, data(false, 0, 600, true)),
        episode(2, 1, data(true, 1, 0, false)),
    ]
}

/// What the fake was asked: each request's path and query, and its Authorization.
type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// A fake Jellyfin server under `/jf` with Alice and Bob (and Carol, when `carol`), handing
/// out at most three items a page, wanting [`KEY`].
async fn server(carol: bool) -> (String, Asked) {
    let asked: Asked = Arc::default();
    let check = |asked: &Asked, uri: &Uri, headers: &HeaderMap| {
        let authorization = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        asked
            .lock()
            .unwrap()
            .push((uri.to_string(), authorization.clone()));
        authorization == format!("MediaBrowser Token=\"{KEY}\"")
    };
    let router = axum::Router::new()
        .route(
            "/jf/Users",
            axum::routing::get(
                move |State(asked): State<Asked>, uri: Uri, headers: HeaderMap| async move {
                    if !check(&asked, &uri, &headers) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    let mut users = vec![
                        json!({ "Id": ALICE, "Name": "Alice" }),
                        json!({ "Id": BOB, "Name": "Bob" }),
                    ];
                    if carol {
                        users.push(
                            json!({ "Id": "cccccccccccccccccccccccccccccccc", "Name": "Carol" }),
                        );
                    }
                    axum::Json(Value::Array(users)).into_response()
                },
            ),
        )
        .route(
            "/jf/Items",
            axum::routing::get(
                move |State(asked): State<Asked>,
                      Query(query): Query<HashMap<String, String>>,
                      uri: Uri,
                      headers: HeaderMap| async move {
                    if !check(&asked, &uri, &headers) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    let all = if query.get("userId").map(String::as_str) == Some(ALICE) {
                        alices_items()
                    } else {
                        Vec::new()
                    };
                    let start: usize = query["StartIndex"].parse().unwrap();
                    let page: Vec<Value> = all.iter().skip(start).take(3).cloned().collect();
                    axum::Json(json!({ "Items": page, "TotalRecordCount": all.len() }))
                        .into_response()
                },
            ),
        )
        .with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/jf", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (address, asked)
}

/// Melete with Alice and Bob; Heat in two copies, Ronin, and The Show's first season, where
/// one file holds episodes 2 and 3.
async fn melete() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    crate::auth::testing::user(&pool, "alice", false).await;
    crate::auth::testing::user(&pool, "bob", false).await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m'),
             (2, 'shows', 'shows', '/s');
         INSERT INTO tmdb_movies (tmdb_id, title, year, genres, fetched_at) VALUES
             (100, 'Heat', 1995, '[]', 0), (200, 'Ronin', 1998, '[]', 0);
         INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (900, 'The Show', 0);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES
             (1, 1, 'Heat (1995)', 'Heat', 1, 'matched', 100),
             (2, 1, 'Ronin (1998)', 'Ronin', 1, 'matched', 200);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (1, 2, 'The Show', 'The Show', 1, 'matched', 900);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES
             (10, 1, 'Heat (1995)/heat.mkv', 1, 1, 1, 1, 1),
             (11, 1, 'Heat (1995)/heat 4k.mkv', 1, 1, 1, 1, 1),
             (20, 1, 'Ronin (1998)/ronin.mkv', 1, 1, 2, 1, 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, episode_end, first_seen_generation, seen_generation) VALUES
             (30, 2, 'The Show/S01E01.mkv', 1, 1, 1, 1, 1, NULL, 1, 1),
             (31, 2, 'The Show/S01E02-E03.mkv', 1, 1, 1, 1, 2, 3, 1, 1),
             (32, 2, 'The Show/S01E04.mkv', 1, 1, 1, 1, 4, NULL, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

fn client_for(address: &str) -> Client {
    Client::new(address, &Secret::new(KEY)).unwrap()
}

/// Each file's progress for a user: position, watched, play count, updated.
async fn progress(pool: &SqlitePool, user: &str) -> Vec<(i64, f64, bool, i64, i64)> {
    sqlx::query_as(
        "SELECT p.file_id, p.position_seconds, p.watched, p.play_count, p.updated_at
         FROM playback_progress p JOIN users u ON u.id = p.user_id
         WHERE u.username = ? ORDER BY p.file_id",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn favourites(pool: &SqlitePool) -> Vec<(Option<i64>, Option<i64>)> {
    sqlx::query_as("SELECT movie_id, series_id FROM favourites ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn brings_over_what_each_person_watched_by_tmdb_id_and_lists_the_rest() {
    let (address, asked) = server(false).await;
    let pool = melete().await;
    // Alice already watched the 4K copy five times, and got further into Ronin here.
    sqlx::raw_sql(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at)
         SELECT id, 11, 0, 1, 5, 50 FROM users WHERE username = 'alice';
         INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at)
         SELECT id, 20, 2000, 0, 0, 60 FROM users WHERE username = 'alice';",
    )
    .execute(&pool)
    .await
    .unwrap();
    let request = Request {
        address: address.clone(),
        users: HashMap::from([(ALICE.to_owned(), "alice".to_owned())]),
        skipped: HashSet::from([BOB.to_owned()]),
        ..Request::default()
    };
    let client = client_for(&address);
    let planned = plan(&pool, &client, &request).await.unwrap();
    let before = progress(&pool, "alice").await;
    let alice = &planned.people[0];
    assert_eq!(planned.people.len(), 1);
    assert_eq!((alice.watched, alice.started, alice.favourites), (3, 2, 2));
    assert_eq!(alice.favourite_episodes, 1);
    assert_eq!(
        alice.not_found,
        [
            "Thief (1981): TMDB 300 isn't in the library",
            "Ronin (1998): no TMDB id on the Jellyfin server",
            "The Show S02E01: no file of it in the library",
        ]
    );
    let shown = report(&planned);
    assert!(shown.contains("Alice → alice"), "{shown}");
    assert!(
        shown.contains("to write: 3 files watched, 1 positions, 2 favourites"),
        "{shown}"
    );
    // A dry run writes nothing.
    assert_eq!(progress(&pool, "alice").await, before);
    assert!(favourites(&pool).await.is_empty());

    apply(&pool, &planned).await.unwrap();
    assert_eq!(
        progress(&pool, "alice").await,
        [
            // Heat's other copy, watched as Jellyfin had it; the 4K copy keeps its five plays.
            (10, 0.0, true, 2, LAST_PLAYED),
            (11, 0.0, true, 5, 50),
            // Ronin stays further along.
            (20, 2000.0, false, 0, 60),
            (30, 0.0, true, 1, LAST_PLAYED),
            // Episode 3 is in the file that starts with episode 2.
            (31, 0.0, true, 1, LAST_PLAYED),
            (32, 600.0, false, 0, LAST_PLAYED),
        ]
    );
    assert_eq!(favourites(&pool).await, [(Some(1), None), (None, Some(1))]);
    let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        crate::api::favourites::version(&pool, alice).await.unwrap(),
        1,
        "the apps hear of the new favourites"
    );
    assert!(progress(&pool, "bob").await.is_empty());

    // Again: nothing more to write, and nothing changes.
    let again = plan(&pool, &client, &request).await.unwrap();
    assert!(
        again.people[0].writes.is_empty(),
        "{:?}",
        again.people[0].writes
    );
    let settled = progress(&pool, "alice").await;
    apply(&pool, &again).await.unwrap();
    assert_eq!(progress(&pool, "alice").await, settled);
    assert_eq!(
        crate::api::favourites::version(&pool, alice).await.unwrap(),
        1
    );

    // The key went in the header alone, never in an address.
    let asked = asked.lock().unwrap();
    assert!(
        asked.len() >= 5,
        "users and Alice's items in pages of three"
    );
    for (uri, authorization) in asked.iter() {
        assert!(!uri.contains(KEY), "{uri}");
        assert_eq!(authorization, &format!("MediaBrowser Token=\"{KEY}\""));
    }
}

#[tokio::test]
async fn a_watched_file_or_one_further_along_is_never_taken_back() {
    let (address, _) = server(false).await;
    let pool = melete().await;
    // Alice finished episode 4 here, and got past Jellyfin's position in Ronin.
    sqlx::raw_sql(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at)
         SELECT id, 32, 0, 1, 1, 70 FROM users WHERE username = 'alice';",
    )
    .execute(&pool)
    .await
    .unwrap();
    let request = Request {
        address: address.clone(),
        users: HashMap::from([(ALICE.to_owned(), "alice".to_owned())]),
        skipped: HashSet::from([BOB.to_owned()]),
        ..Request::default()
    };
    let planned = plan(&pool, &client_for(&address), &request).await.unwrap();
    assert!(
        !planned.people[0]
            .writes
            .iter()
            .any(|w| matches!(w, Write::Position { file: 32, .. })),
        "{:?}",
        planned.people[0].writes
    );
    // Written meanwhile, after the plan: the write still keeps what's further along.
    sqlx::raw_sql(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at)
         SELECT id, 20, 5000, 0, 0, 80 FROM users WHERE username = 'alice';",
    )
    .execute(&pool)
    .await
    .unwrap();
    apply(&pool, &planned).await.unwrap();
    let found = progress(&pool, "alice").await;
    assert!(found.contains(&(32, 0.0, true, 1, 70)), "{found:?}");
    assert!(found.contains(&(20, 5000.0, false, 0, 80)), "{found:?}");
}

#[tokio::test]
async fn every_user_must_be_mapped_or_skipped_and_named_users_must_exist() {
    let (address, _) = server(true).await;
    let pool = melete().await;
    let client = client_for(&address);
    let alice_only = Request {
        address: address.clone(),
        users: HashMap::from([(ALICE.to_owned(), "alice".to_owned())]),
        skipped: HashSet::from([BOB.to_owned()]),
        ..Request::default()
    };
    let err = plan(&pool, &client, &alice_only)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cccccccccccccccccccccccccccccccc  Carol: map it with --user"),
        "{err}"
    );
    let (address, _) = server(false).await;
    let wrong = Request {
        address: address.clone(),
        users: HashMap::from([
            (ALICE.to_owned(), "nobody".to_owned()),
            (
                "dddddddddddddddddddddddddddddddd".to_owned(),
                "bob".to_owned(),
            ),
        ]),
        skipped: HashSet::from([BOB.to_owned()]),
        ..Request::default()
    };
    let err = plan(&pool, &client_for(&address), &wrong)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("nobody: no such Melete user"), "{err}");
    assert!(
        err.contains("dddddddddddddddddddddddddddddddd: no such user on the Jellyfin server"),
        "{err}"
    );
    // A refused key is said plainly, without the key.
    let refused = Client::new(&address, &Secret::new("wrong-key")).unwrap();
    let err = plan(&pool, &refused, &alice_only)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("API key refused") && !err.contains("wrong-key"),
        "{err}"
    );
    assert!(progress(&pool, "alice").await.is_empty());
}

#[test]
fn reads_its_arguments_and_the_key_from_a_file_or_the_environment() {
    let request = parse(&[
        "http://192.168.1.10:8096",
        "--user",
        "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA=alice",
        "--skip-user",
        BOB,
        "--apply",
    ])
    .unwrap();
    assert_eq!(request.address, "http://192.168.1.10:8096");
    assert_eq!(request.users[ALICE], "alice");
    assert!(request.skipped.contains(BOB) && request.apply);
    assert!(parse(&[]).is_err());
    assert!(parse(&["--apply"]).is_err());
    assert!(parse(&["http://x", "--user", "no-equals"]).is_err());
    assert!(parse(&["http://x", "--key", "secret"]).is_err());
    let err = parse(&["http://x", "secret"]).unwrap_err().to_string();
    assert!(
        !err.contains("secret"),
        "a stray value isn't repeated: {err}"
    );

    let no_env = |_: &str| None;
    let err = client(&request, &no_env).err().unwrap().to_string();
    assert!(err.contains(KEY_VARIABLE), "{err}");
    let env = |name: &str| (name == KEY_VARIABLE).then(|| KEY.to_owned());
    assert!(client(&request, &env).is_ok());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    std::fs::write(&file, format!("{KEY}\n")).unwrap();
    let from_file = Request {
        key_file: Some(file.display().to_string()),
        ..request
    };
    assert!(client(&from_file, &no_env).is_ok());
}

#[test]
fn reads_jellyfins_moments() {
    assert_eq!(
        unix_seconds("2024-05-03T21:14:07.1234567Z"),
        Some(LAST_PLAYED)
    );
    assert_eq!(unix_seconds("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(unix_seconds("2024-13-03T21:14:07Z"), None);
    assert_eq!(unix_seconds("yesterday"), None);
}
