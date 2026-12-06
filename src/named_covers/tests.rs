use super::testing::{JPEG, asked, start};
use super::*;
use crate::named_covers::client::Source;

const DAY: i64 = 24 * 3600;

async fn set(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(name)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

/// Albums by Portishead, each named for what the fake has for it, and three that have a cover
/// already: one in their folder, one in a track's tags, one from the archive.
async fn library() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', '/path/to/music');
         INSERT INTO music_artists (id, key, name) VALUES (1, 'name:portishead', 'Portishead');
         INSERT INTO mb_releases (id, release_group_id, title, artist_credit, cover_front,
             fetched_at) VALUES ('rel', 'b1392450-e666-3926-a536-22c65f834433', 'x', '[]', 1, 0);
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation, cover_file, match_status, match_release_id) VALUES
             (1, 1, 'k1', 'Mixtape One', 1, 'Portishead', 'a1', 1, NULL, NULL, NULL),
             (2, 1, 'k2', 'Tape Two', 1, 'Portishead', 'a2', 1, NULL, NULL, NULL),
             (3, 1, 'k3', 'Nothing', 1, 'Portishead', 'a3', 1, NULL, NULL, NULL),
             (4, 1, 'k4', 'Near Miss', 1, 'Portishead', 'a4', 1, NULL, NULL, NULL),
             (5, 1, 'k5', 'Foreign', 1, 'Portishead', 'a5', 1, NULL, NULL, NULL),
             (6, 1, 'k6', 'Own Folder', 1, 'Portishead', 'a6', 1, 'a6/cover.jpg', NULL, NULL),
             (7, 1, 'k7', 'Tagged', 1, 'Portishead', 'a7', 1, NULL, NULL, NULL),
             (8, 1, 'k8', 'Archived', 1, 'Portishead', 'a8', 1, NULL, 'matched', 'rel');
         INSERT INTO music_tracks (library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist,
             track_number, genres, has_picture) VALUES
             (1, 'a7/01.mp3', 1, 1, 1, 1, 7, 1, 'One', 'Portishead', 1, '[]', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn rows(pool: &SqlitePool) -> Vec<(i64, String, Option<String>)> {
    sqlx::query_as("SELECT album_id, title, source FROM album_named_covers ORDER BY album_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// The albums the fake was asked about, by title, in the order asked.
fn titles_asked(log: &super::testing::Log) -> Vec<String> {
    asked(log)
        .iter()
        .filter_map(|a| a.strip_prefix("deezer artist:\"Portishead\" album:\""))
        .map(|t| t.trim_end_matches('"').to_owned())
        .collect()
}

#[tokio::test]
async fn nothing_is_asked_while_the_setting_is_off() {
    let pool = library().await;
    let covers = tempfile::tempdir().unwrap();
    let (client, log) = start().await;
    let looked = look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO).await;
    assert_eq!(looked.unwrap(), Looked::default());
    set(&pool, "MELETE_COVERS_BY_NAME", "off").await;
    let looked = look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO).await;
    assert_eq!(looked.unwrap(), Looked::default());
    assert!(asked(&log).is_empty(), "{:?}", asked(&log));
    assert!(rows(&pool).await.is_empty());
}

#[tokio::test]
async fn deezer_first_then_apple_and_only_an_exact_match() {
    let pool = library().await;
    set(&pool, "MELETE_COVERS_BY_NAME", "on").await;
    let covers = tempfile::tempdir().unwrap();
    let (client, log) = start().await;
    let looked = look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(
        looked,
        Looked {
            looked_up: 5,
            found: 2,
            failed: 0
        }
    );
    // Albums with a cover of their own or the archive's are never asked about.
    assert_eq!(
        titles_asked(&log),
        ["Mixtape One", "Tape Two", "Nothing", "Near Miss", "Foreign"]
    );
    assert_eq!(
        rows(&pool).await,
        [
            (1, "Mixtape One".into(), Some("deezer".into())),
            (2, "Tape Two".into(), Some("itunes".into())),
            (3, "Nothing".into(), None),
            (4, "Near Miss".into(), None),
            (5, "Foreign".into(), None),
        ]
    );
    let all = asked(&log);
    // Only the artist and title leave the server: Deezer's query, and Apple's term with the
    // two fixed parameters, nothing else.
    assert!(all.contains(&"deezer artist:\"Portishead\" album:\"Mixtape One\"".to_owned()));
    assert!(
        all.contains(&"itunes term=Portishead+Tape+Two&entity=album&limit=25".to_owned()),
        "{all:?}"
    );
    // Apple is asked only when Deezer had none.
    assert!(
        !all.iter()
            .any(|a| a.starts_with("itunes term=Portishead+Mixtape"))
    );
    // The first exact match's cover, Apple's at 1000 pixels; none from a foreign host, nor
    // from plain http.
    let images: Vec<&String> = all.iter().filter(|a| a.starts_with("image ")).collect();
    assert_eq!(
        images,
        [
            "image /images/one.jpg",
            "image /image/thumb/two/1000x1000bb.jpg"
        ]
    );
    let (name, path) = kept(&pool, covers.path(), 1).await.unwrap().unwrap();
    assert!(name.starts_with("named:1:"), "{name}");
    assert_eq!(std::fs::read(&path).unwrap(), JPEG);
    assert!(kept(&pool, covers.path(), 3).await.unwrap().is_none());
}

#[tokio::test]
async fn each_album_is_asked_once_and_a_none_again_only_after_90_days() {
    let pool = library().await;
    set(&pool, "MELETE_COVERS_BY_NAME", "on").await;
    let covers = tempfile::tempdir().unwrap();
    let (client, log) = start().await;
    let now = 1_000 * DAY;
    look_up_library(&pool, &client, covers.path(), now, Duration::ZERO)
        .await
        .unwrap();
    let first = asked(&log).len();
    let later = now + 89 * DAY;
    let looked = look_up_library(&pool, &client, covers.path(), later, Duration::ZERO).await;
    assert_eq!(looked.unwrap(), Looked::default());
    assert_eq!(
        asked(&log).len(),
        first,
        "nothing asked again within the window"
    );
    // After 90 days the nones are asked about again, the found ones never.
    log.lock().unwrap().clear();
    let after = now + 91 * DAY;
    look_up_library(&pool, &client, covers.path(), after, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(titles_asked(&log), ["Nothing", "Near Miss", "Foreign"]);
    // A renamed album is asked about again, and its old cover isn't served meanwhile.
    sqlx::query("UPDATE music_albums SET title = 'Tape Three' WHERE id = 2")
        .execute(&pool)
        .await
        .unwrap();
    assert!(kept(&pool, covers.path(), 2).await.unwrap().is_none());
    log.lock().unwrap().clear();
    look_up_library(&pool, &client, covers.path(), after, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(titles_asked(&log), ["Tape Three"]);
    let row: (String, Option<String>) =
        sqlx::query_as("SELECT title, digest FROM album_named_covers WHERE album_id = 2")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row, ("Tape Three".into(), None));
    // Its old cover's file goes with it.
    assert_eq!(std::fs::read_dir(folder(covers.path())).unwrap().count(), 1);
}

#[tokio::test]
async fn a_failed_lookup_is_kept_nowhere_and_asked_again() {
    let pool = library().await;
    set(&pool, "MELETE_COVERS_BY_NAME", "on").await;
    sqlx::query("UPDATE music_albums SET missing_since = 1 WHERE id <= 5")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation) VALUES
             (9, 1, 'k9', 'Broken', 1, 'Portishead', 'a9', 1),
             (10, 1, 'k10', 'Quota', 1, 'Portishead', 'a10', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let covers = tempfile::tempdir().unwrap();
    let (client, log) = start().await;
    let looked = look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO).await;
    assert_eq!(
        looked.unwrap(),
        Looked {
            looked_up: 2,
            found: 0,
            failed: 2
        }
    );
    assert!(rows(&pool).await.is_empty());
    // Apple isn't asked in Deezer's place when Deezer fails.
    assert!(!asked(&log).iter().any(|a| a.starts_with("itunes")));
    look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(titles_asked(&log), ["Broken", "Quota", "Broken", "Quota"]);
}

#[tokio::test]
async fn with_musicbrainz_on_an_album_waits_for_matching_and_compilations_are_skipped() {
    let pool = library().await;
    set(&pool, "MELETE_COVERS_BY_NAME", "on").await;
    set(&pool, "MELETE_MUSICBRAINZ", "on").await;
    sqlx::raw_sql(
        "UPDATE music_albums SET match_status = 'unmatched' WHERE id = 1;
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation, compilation, match_status) VALUES
             (9, 1, 'k9', 'Tape Two', NULL, 'Various Artists', 'a9', 1, 1, 'unmatched');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let covers = tempfile::tempdir().unwrap();
    let (client, log) = start().await;
    look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(titles_asked(&log), ["Mixtape One"]);
    assert!(!asked(&log).iter().any(|a| a.contains("Various")));
}

#[tokio::test]
async fn files_no_album_keeps_are_forgotten() {
    let pool = library().await;
    set(&pool, "MELETE_COVERS_BY_NAME", "on").await;
    let covers = tempfile::tempdir().unwrap();
    let (client, _) = start().await;
    look_up_library(&pool, &client, covers.path(), DAY, Duration::ZERO)
        .await
        .unwrap();
    std::fs::write(folder(covers.path()).join("99-stray.img"), b"x").unwrap();
    assert_eq!(forget_unkept(&pool, covers.path()).await.unwrap(), 1);
    assert_eq!(std::fs::read_dir(folder(covers.path())).unwrap().count(), 2);
    assert!(kept(&pool, covers.path(), 1).await.unwrap().is_some());
}

#[tokio::test]
async fn the_client_refuses_a_cover_off_the_services_image_servers() {
    let (client, log) = start().await;
    assert_eq!(client.find("Portishead", "Foreign").await.unwrap(), None);
    assert!(!asked(&log).iter().any(|a| a.starts_with("image ")));
    let found = client
        .find("Portishead", "Mixtape One")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.source, Source::Deezer);
    assert_eq!(found.bytes, JPEG);
}
