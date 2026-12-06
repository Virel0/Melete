//! Covers found by name: an album's `cover` once one is found, served by the cover route after
//! the album's own and the archive's, still when the setting is off.

use super::*;
use crate::named_covers::testing as fake;

#[tokio::test]
async fn an_album_gets_the_cover_found_by_name_and_the_route_serves_it() {
    let f = fixture(None).await;
    // An album with nothing: no folder image, no picture in its tags, no archive cover.
    sqlx::raw_sql(
        "INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation) VALUES (5, 1, 'k5', 'Mixtape One', 2, 'Portishead', 'p/mix', 1);
         INSERT INTO music_tracks (library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist,
             track_number, genres, has_picture) VALUES
             (1, 'p/mix/01.flac', 1, 1, 1, 1, 5, 1, 'Intro', 'Portishead', 1, '[]', 0);
         INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_COVERS_BY_NAME', 'on', 0);",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let cover = "/api/v1/music/albums/5/cover";
    let (_, album) = json_of(&f, "/api/v1/music/albums/5").await;
    assert_eq!(album["cover"], Value::Null);
    assert_eq!(get(&f, cover, None).await.status(), StatusCode::NOT_FOUND);

    let (client, log) = fake::start().await;
    let covers = f.covers.path().join("music");
    let now = crate::db::unix_now();
    let looked =
        crate::named_covers::look_up_library(&f.pool, &client, &covers, now, Duration::ZERO)
            .await
            .unwrap();
    assert_eq!(looked.found, 1);
    // Dummy has a picture in its tags and Kid A the archive's: neither is asked about.
    assert!(
        !fake::asked(&log)
            .iter()
            .any(|a| a.contains("Dummy") || a.contains("Kid A") || a.contains("OK Computer")),
        "{:?}",
        fake::asked(&log)
    );

    let (_, album) = json_of(&f, "/api/v1/music/albums/5").await;
    assert_eq!(album["cover"], cover);
    let response = get(&f, cover, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], fake::JPEG);
    // Its colours can be worked out from it, as from any cover on the server.
    let (source, bytes) = crate::cover_colours::current(&f.pool, &covers, 5)
        .await
        .unwrap()
        .unwrap();
    assert!(source.starts_with("named:5:"), "{source}");
    assert_eq!(bytes, fake::JPEG);

    // Turned off, nothing more is looked up, and what was found is still served.
    sqlx::query("UPDATE settings SET value = 'off' WHERE name = 'MELETE_COVERS_BY_NAME'")
        .execute(&f.pool)
        .await
        .unwrap();
    let (_, album) = json_of(&f, "/api/v1/music/albums/5").await;
    assert_eq!(album["cover"], cover);
    assert_eq!(get(&f, cover, None).await.status(), StatusCode::OK);

    // A cover of the album's own comes first.
    sqlx::query("UPDATE music_albums SET cover_file = 'r/ok/cover.jpg' WHERE id = 5")
        .execute(&f.pool)
        .await
        .unwrap();
    let response = get(&f, cover, None).await;
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"\xff\xd8\xff folder cover");
}
