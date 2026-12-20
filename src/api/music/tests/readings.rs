//! Titles' readings in Latin letters and English ([`crate::title_readings`]): beside the text
//! in every list and page, null where there's none, and found by search.

use super::*;

/// The fixture with a Japanese album, its readings worked out and its English as LibreTranslate
/// would have given it.
async fn with_japanese() -> Fixture {
    let f = fixture(None).await;
    sqlx::raw_sql(
        "INSERT INTO music_artists (id, key, name) VALUES (10, 'name:kitani', 'キタニタツヤ');
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, year,
             folder, seen_generation) VALUES
             (10, 1, 'k10', '青のすみか', 10, 'キタニタツヤ', 2023, 'k/ao', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist,
             track_number, genres, has_picture) VALUES
             (10, 1, 'k/ao/01.flac', 1, 1, 1, 1, 10, 1, '青のすみか', 'キタニタツヤ', 1, '[]', 0),
             (11, 1, 'k/ao/02.flac', 1, 1, 1, 1, 10, 1, '残響', NULL, 2, '[]', 0);",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    crate::search_keys::fill(&f.pool).await.unwrap();
    crate::title_readings::fill(&f.pool).await.unwrap();
    sqlx::raw_sql(
        "UPDATE music_tracks SET title_english = 'Where Our Blue Is', artist_english = '',
             reading_key = NULL WHERE id = 10;
         UPDATE music_tracks SET title_english = 'Reverberation', artist_english = '',
             reading_key = NULL WHERE id = 11;
         UPDATE music_albums SET title_english = 'Where Our Blue Is', artist_english = '',
             reading_key = NULL WHERE id = 10;",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    crate::title_readings::rekey(&f.pool).await.unwrap();
    f
}

fn track<'a>(page: &'a Value, title: &str) -> &'a Value {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == title)
        .unwrap()
}

#[tokio::test]
async fn readings_and_english_come_beside_the_text_and_null_where_there_are_none() {
    let f = with_japanese().await;
    let (_, tracks) = json_of(&f, "/api/v1/music/tracks?album_id=10").await;
    let ao = track(&tracks, "青のすみか");
    assert_eq!(ao["title_reading"], "Ao no Sumika");
    assert_eq!(ao["title_english"], "Where Our Blue Is");
    assert!(ao["artist_reading"].as_str().is_some_and(|r| !r.is_empty()));
    assert_eq!(
        ao["artist_english"],
        Value::Null,
        "LibreTranslate added nothing"
    );
    assert_eq!(ao["album_reading"], "Ao no Sumika");
    assert_eq!(ao["album_english"], "Where Our Blue Is");
    // A track naming no artist shows its album's, and the album artist's reading with it.
    let zankyou = track(&tracks, "残響");
    assert_eq!(zankyou["title_reading"], "Zankyou");
    assert_eq!(zankyou["artist"], "キタニタツヤ");
    assert_eq!(zankyou["artist_reading"], ao["artist_reading"]);

    // English text has none, and the fields are there all the same.
    let (_, all) = json_of(&f, "/api/v1/music/tracks?q=airbag").await;
    let airbag = track(&all, "Airbag");
    for field in [
        "title_reading",
        "title_english",
        "artist_reading",
        "artist_english",
        "album_reading",
        "album_english",
    ] {
        assert_eq!(airbag.get(field), Some(&Value::Null), "{field}");
    }

    let (_, album) = json_of(&f, "/api/v1/music/albums/10").await;
    assert_eq!(album["title_reading"], "Ao no Sumika");
    assert_eq!(album["title_english"], "Where Our Blue Is");
    assert_eq!(album["artist_reading"], ao["artist_reading"]);
    assert_eq!(album["artist_english"], Value::Null);
    assert_eq!(album["track_list"][0]["title_reading"], "Ao no Sumika");
    let (_, albums) = json_of(&f, "/api/v1/music/albums?artist_id=1").await;
    assert_eq!(albums["items"][0]["title_reading"], Value::Null);

    let (_, artist) = json_of(&f, "/api/v1/music/artists/10").await;
    assert_eq!(artist["name_reading"], ao["artist_reading"]);
    assert_eq!(artist["name_english"], Value::Null);
    assert_eq!(artist["album_list"][0]["title_reading"], "Ao no Sumika");
    let (_, artists) = json_of(&f, "/api/v1/music/artists?q=radiohead").await;
    assert_eq!(artists["items"][0]["name_reading"], Value::Null);
}

#[tokio::test]
async fn search_finds_titles_by_their_reading_and_english() {
    let f = with_japanese().await;
    for q in [
        "aonosumika",
        "ao%20no%20sumika",
        "AO-NO-SUMIKA",
        "ao%20n%C5%8D%20sumika",
        "where%20our%20blue",
    ] {
        let (_, tracks) = json_of(&f, &format!("/api/v1/music/tracks?q={q}")).await;
        assert!(
            titles(&tracks).contains(&"青のすみか"),
            "{q}: {:?}",
            titles(&tracks)
        );
        let (_, songs) = json_of(&f, &format!("/api/v1/music/tracks?q_in=track&q={q}")).await;
        assert_eq!(titles(&songs), ["青のすみか"], "{q}");
        let (_, albums) = json_of(&f, &format!("/api/v1/music/albums?q={q}")).await;
        assert_eq!(titles(&albums), ["青のすみか"], "{q}");
    }
    // A track's own English, and its album's in the full search but not as a song.
    let (_, songs) = json_of(&f, "/api/v1/music/tracks?q_in=track&q=reverberation").await;
    assert_eq!(titles(&songs), ["残響"]);
    let (_, songs) = json_of(&f, "/api/v1/music/tracks?q=zankyou").await;
    assert_eq!(titles(&songs), ["残響"]);

    // An artist by the reading of their name, spaces aside.
    let reading: String =
        sqlx::query_scalar("SELECT name_reading FROM music_artists WHERE id = 10")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let q = reading.replace(' ', "");
    let (_, artists) = json_of(&f, &format!("/api/v1/music/artists?q={q}")).await;
    assert_eq!(names(&artists), ["キタニタツヤ"]);
    let (_, songs) = json_of(&f, &format!("/api/v1/music/tracks?q_in=track&q={q}")).await;
    assert_eq!(
        titles(&songs),
        ["青のすみか", "残響"],
        "by the album's artist too"
    );

    // What searches found before, they still find.
    let (_, tracks) = json_of(&f, "/api/v1/music/tracks?q_in=track&q=%E9%9D%92%E3%81%AE").await;
    assert_eq!(titles(&tracks), ["青のすみか"]);
    let (_, none) = json_of(&f, "/api/v1/music/albums?q=sumikax").await;
    assert_eq!(none["total"], 0);
}
