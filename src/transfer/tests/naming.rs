//! What a download's files and folders are called, and what stops a copy before it starts.

use super::*;

#[tokio::test]
async fn a_pack_with_a_subtitle_folder_per_episode_comes_home() {
    let r = rig().await;
    sqlx::raw_sql(
        "INSERT INTO wanted_series (id, tvdb_id, title, year, monitored, series_type, source,
                 added_at, library_id)
             VALUES (1, 1, 'Show', 2020, 1, 'standard', 'sonarr', 0, 2)",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let subtitle = |n: u8| format!("1\n00:00:01,000 --> 00:00:02,000\nLine {n}\n").into_bytes();
    let listed = r.seed(&[
        ("P/Show.S01E01.mkv", data(100, 1)),
        ("P/Show.S01E02.mkv", data(100, 2)),
        ("P/Subs/Show.S01E01/2_English.srt", subtitle(1)),
        ("P/Subs/Show.S01E02/2_English.srt", subtitle(2)),
        // Whose these are can't be told, so they stay behind.
        ("P/One/French.srt", subtitle(3)),
        ("P/Two/French.srt", subtitle(4)),
    ]);
    let id = r
        .download(None, Some((1, 1)), "/home/user/Completed", &listed)
        .await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    let dir = r.local.path().join("shows/Show (2020)/Season 01");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Show.S01E01.2.English.en.srt",
            "Show.S01E01.mkv",
            "Show.S01E02.2.English.en.srt",
            "Show.S01E02.mkv"
        ]
    );
    // Found beside its video, in its language.
    let beside = crate::subtitles::sidecars(&dir.join("Show.S01E02.mkv")).unwrap();
    assert_eq!(beside.len(), 1);
    assert_eq!(beside[0].language.as_deref(), Some("en"));
}

#[test]
fn a_long_name_is_copied_under_a_shorter_one() {
    let dir = Path::new("/m");
    let long = format!("{}.mkv", "あ".repeat(82));
    let partial = partial_path(dir, &long, 7).unwrap();
    let name = partial.file_name().unwrap().to_str().unwrap();
    assert!(name.len() <= 255, "{}", name.len());
    assert!(name.starts_with(".ああ") && name.ends_with(".7.melete-part"));
    let other = partial_path(dir, &format!("{}い.mkv", "あ".repeat(81)), 7).unwrap();
    assert_ne!(partial, other, "told apart though they start alike");
    assert!(partial_path(dir, &"a".repeat(256), 7).is_err());
}

#[test]
fn a_folders_name_is_never_too_long_nor_empty() {
    let name = folder_name(&"長い".repeat(90), Some(2024));
    assert!(name.len() <= 255 && name.ends_with("い (2024)") || name.ends_with("長 (2024)"));
    assert_eq!(folder_name("???", Some(2019)), "Untitled (2019)");
    assert_eq!(folder_name("???", None), "");
}

/// Two films of one name and year never share a folder, whichever comes first.
#[tokio::test]
async fn two_titles_of_the_same_name_and_year_get_a_folder_each() {
    let r = rig().await;
    let first = r.want_movie(None).await;
    let files = r.seed(&[("A/a.mkv", data(100, 1))]);
    let id = r
        .download(Some(first), None, "/home/user/Completed", &files)
        .await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (.., destination, _) = r.state(id).await;
    assert!(destination.unwrap().ends_with("movies/Some Movie (2024)"));
    // Until it's scanned, what else comes for it goes there too, though another of its name, but
    // for a sign no folder can have, is wanted by then.
    sqlx::query(
        "INSERT INTO wanted_movies (id, tmdb_id, title, year, monitored, source, added_at, library_id)
             VALUES (49, 3, 'Some: Movie?', 2024, 1, 'manual', 0, 1)",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let files = r.seed(&[("C/c.mkv", data(100, 3))]);
    let id = r
        .download(Some(first), None, "/home/user/Completed", &files)
        .await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (.., destination, _) = r.state(id).await;
    assert!(destination.unwrap().ends_with("movies/Some Movie (2024)"));
    // It's in the library, and yet another film of that name is wanted.
    sqlx::raw_sql(
        "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation, arr_tmdb_id)
             VALUES (5, 1, 'Some Movie (2024)', 'Some Movie', 1, 1);
         INSERT INTO wanted_movies (id, tmdb_id, title, year, monitored, source, added_at, library_id)
             VALUES (50, 2, 'Some Movie', 2024, 1, 'manual', 0, 1)",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let files = r.seed(&[("B/b.mkv", data(100, 2))]);
    let id = r
        .download(Some(50), None, "/home/user/Completed", &files)
        .await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert!(
        destination
            .unwrap()
            .ends_with("movies/Some Movie (2024) {tmdb-2}")
    );
}

/// A copy there's no room for waits, asking the download server nothing and leaving nothing.
#[tokio::test]
async fn a_copy_there_is_no_room_for_waits() {
    let r = rig().await;
    let wanted = r.want_movie(None).await;
    let files = r#"[{"path": "Huge/huge.mkv", "size": 4000000000000000000}]"#;
    let id = r
        .download(Some(wanted), None, "/home/user/Completed", files)
        .await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, _, attempts) = r.state(id).await;
    let message = message.unwrap();
    assert_eq!((state.as_str(), attempts), ("completed", 0), "{message}");
    assert!(
        message.starts_with("waiting for room: it needs "),
        "{message}"
    );
    assert!(!r.local.path().join("movies/Some Movie (2024)").exists());
}
