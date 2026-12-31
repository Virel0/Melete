use super::*;
use crate::db;
use crate::progress::{self, Step};

const RECORDING: &str = "7d3a3d0b-0f4b-4b6f-9c8e-0a9b1f2c3d4e";

/// A music library last scanned at 100, and the wanted song 2, "Creep" by Radiohead.
async fn rig() -> SqlitePool {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO libraries (id, name, kind, path, last_scan_at)
             VALUES (3, 'music', 'music', '/media/music', 100);
         INSERT INTO wanted_songs (id, title, artist, length_seconds, mb_recording_id, library_id, source, added_at)
             VALUES (2, 'Creep', 'Radiohead', 238, ?, 3, 'manual', 0);",
    )
    .bind(RECORDING)
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// The song's own download, in the library at `at`.
async fn came_in(pool: &SqlitePool, at: i64) {
    sqlx::query(
        "INSERT INTO downloads (id, source, soulseek, title, wanted_song_id, decision, state, placed,
             added_at, updated_at)
         VALUES (9, 'soulseek', '{}', 'Radiohead - Creep', 2, '{}', 'imported',
             '[\"/media/music/Radiohead/Singles/Creep.flac\"]', 0, ?)",
    )
    .bind(at)
    .execute(pool)
    .await
    .unwrap();
}

/// A track of album `album` as a scan made it, `title` by `artist`, `seconds` long.
async fn scanned(pool: &SqlitePool, path: &str, title: &str, artist: &str, seconds: f64) {
    sqlx::query(
        "INSERT OR IGNORE INTO music_albums (id, library_id, key, title, artist_name, folder, seen_generation,
             match_release_group_id)
         VALUES (7, 3, 'k', 'Now 99', 'Various Artists', 'Radiohead/Singles', 1, 'rg-pablo');
         INSERT INTO music_tracks (library_id, rel_path, size, modified_at, first_seen_generation, seen_generation,
             tagged, title, artist, album_id, duration_seconds)
         VALUES (3, ?, 1, 1, 1, 1, 1, ?, ?, 7, ?);",
    )
    .bind(path)
    .bind(title)
    .bind(artist)
    .bind(seconds)
    .execute(pool)
    .await
    .unwrap();
}

/// The song's album, wanted for it and fetched.
async fn album_came_in(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
             VALUES (1, 'mb-a', 'Radiohead', 1, 'none', 'manual', 0);
         INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at)
             VALUES (5, 1, 'rg-pablo', 'Pablo Honey', 1, 'manual', 0);
         UPDATE wanted_songs SET wanted_album_id = 5;
         INSERT INTO downloads (id, source, soulseek, title, wanted_album_id, decision, state, added_at, updated_at)
             VALUES (8, 'soulseek', '{}', 'Radiohead - Pablo Honey', 5, '{}', 'imported', 0, 50);",
    )
    .execute(pool)
    .await
    .unwrap();
}

async fn one(pool: &SqlitePool) -> Arrived {
    let mut all = arrived(pool).await.unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

async fn step(pool: &SqlitePool) -> (Step, Option<String>) {
    let p = progress::of(pool, "song", 2).await.unwrap().unwrap();
    (p.step, p.message)
}

#[tokio::test]
async fn a_song_waits_for_the_scan_then_is_where_its_tags_put_it() {
    let pool = rig().await;
    assert_eq!(arrived(&pool).await.unwrap(), [], "nothing came in yet");
    came_in(&pool, 150).await;
    let waiting = one(&pool).await;
    assert_eq!(waiting.standing, Standing::Waiting);
    assert_eq!(
        waiting.file.as_deref(),
        Some("Radiohead/Singles/Creep.flac")
    );
    let (now, word) = step(&pool).await;
    assert_eq!(now, Step::InLibrary);
    assert!(word.unwrap().contains("once the library is scanned"));

    // Its file, under the name and album its sharer gave it: it's still the song's own file.
    scanned(
        &pool,
        "Radiohead/Singles/Creep.flac",
        "Track 04",
        "Various",
        238.0,
    )
    .await;
    let here = one(&pool).await;
    assert_eq!(here.standing, Standing::Here);
    let track = here.track.unwrap();
    assert_eq!(
        (
            track.title.as_str(),
            track.album_id,
            track.album.as_str(),
            track.album_artist
        ),
        ("Track 04", 7, "Now 99", "Various Artists".into())
    );
    assert_eq!(step(&pool).await, (Step::InLibrary, None));
}

#[tokio::test]
async fn a_file_the_scan_didnt_find_is_said_so() {
    let pool = rig().await;
    came_in(&pool, 50).await;
    let unseen = one(&pool).await;
    assert_eq!((unseen.standing, unseen.track), (Standing::Unseen, None));
    let (_, word) = step(&pool).await;
    assert!(word.unwrap().contains("didn't find it"));
}

#[tokio::test]
async fn an_album_that_came_without_the_song_doesnt_count_as_the_song() {
    let pool = rig().await;
    album_came_in(&pool).await;
    // The library doesn't show the album yet, so nothing is said against it.
    assert_eq!(standing(&pool, 2).await.unwrap(), None);
    assert_eq!(step(&pool).await.0, Step::InLibrary);

    scanned(
        &pool,
        "Radiohead/Pablo Honey/01.flac",
        "You",
        "Radiohead",
        208.0,
    )
    .await;
    assert_eq!(one(&pool).await.standing, Standing::NotOnAlbum);
    let (now, word) = step(&pool).await;
    assert_eq!(now, Step::Failed);
    assert_eq!(word.as_deref(), Some("its album came in without this song"));
    assert!(
        !crate::song_search::taken(&pool, 2).await.unwrap(),
        "so it's searched for on its own"
    );

    // Titled otherwise but as long: it may be the song, so it isn't fetched again.
    scanned(
        &pool,
        "Radiohead/Pablo Honey/02.flac",
        "クリープ",
        "Radiohead",
        238.6,
    )
    .await;
    assert_eq!(standing(&pool, 2).await.unwrap(), None);
    assert_eq!(step(&pool).await.0, Step::InLibrary);

    scanned(
        &pool,
        "Radiohead/Pablo Honey/03.flac",
        "Creep (Remastered)",
        "Radiohead",
        239.0,
    )
    .await;
    assert_eq!(standing(&pool, 2).await.unwrap(), Some(Standing::Here));
    assert_eq!(one(&pool).await.track.unwrap().title, "Creep (Remastered)");
}

#[tokio::test]
async fn a_song_from_youtube_is_found_by_its_file_too() {
    let pool = rig().await;
    sqlx::query(
        "INSERT INTO song_youtube (wanted_song_id, state, video, placed, started_at, updated_at)
         VALUES (2, 'imported', 'abcdefghijk', 'Radiohead/Singles/Creep.opus', 0, 150)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(one(&pool).await.standing, Standing::Waiting);
    let (now, word) = step(&pool).await;
    assert_eq!(now, Step::InLibrary);
    assert!(word.unwrap().starts_with("from YouTube; "));
    scanned(
        &pool,
        "Radiohead/Singles/Creep.opus",
        "Creep",
        "Radiohead",
        238.0,
    )
    .await;
    assert_eq!(one(&pool).await.standing, Standing::Here);
    assert_eq!(step(&pool).await.1.as_deref(), Some("from YouTube"));
}
