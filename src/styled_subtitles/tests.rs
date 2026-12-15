use serde_json::json;

use super::*;

/// The episode file 2 is.
const VIDEO: &str = "Frieren/Season 1/[Raw] Frieren - S01E02 (1080p).mkv";

pub(crate) struct World {
    pub pool: SqlitePool,
    pub tools: Tools,
    _dir: tempfile::TempDir,
}

/// An anime library holding episode 2 of Frieren's first season (file 2, 24 minutes, no
/// subtitles in it), probed; nothing beside it yet.
pub(crate) async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("anime");
    let video = library.join(VIDEO);
    std::fs::create_dir_all(video.parent().unwrap()).unwrap();
    std::fs::write(&video, b"").unwrap();
    let pool = crate::db::open_in_memory().await;
    let info = json!({"container": "matroska,webm", "duration_seconds": 1440.0, "bit_rate": null,
                      "video": [], "audio": [], "subtitles": []});
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r#"INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'anime', 'shows', '{library}', 'anime');
         INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (2001, 'Sousou no Frieren', 0);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (1, 1, 'Frieren', 'Frieren', 1, 'matched', 2001);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id, season,
             episode, first_seen_generation, seen_generation) VALUES
             (2, 1, '{VIDEO}', 7, 9, 1, 1, 2, 1, 1);
         INSERT INTO media_probes (file_id, size, modified_at, probed_at, info) VALUES
             (2, 7, 9, 1, '{info}');"#,
        library = library.display(),
    )))
    .execute(&pool)
    .await
    .unwrap();
    let tools = Tools {
        pool: pool.clone(),
        subtitles: dir.path().join("subtitles"),
    };
    World {
        pool,
        tools,
        _dir: dir,
    }
}

#[tokio::test]
async fn removing_takes_away_the_kept_subtitles_and_their_folder() {
    let world = world().await;
    let kept = Kept {
        file_id: 2,
        size: 7,
        modified_at: 9,
        language: "en".into(),
        source: "feed.example.org".into(),
        release: "[Group] Frieren - 02 (1080p)".into(),
        fitted_by: "subtitles".into(),
        pieces: vec![Piece {
            from: 0.0,
            offset: 2.5,
        }],
        lines: 300,
        matched: 280,
        fonts: Vec::new(),
        fetched_at: 5,
    };
    keep(
        &world.pool,
        &world.tools.subtitles,
        &kept,
        "[Script Info]\n",
        &[],
    )
    .await
    .unwrap();
    let folder = keeping::folder(&world.tools.subtitles, 2, 7, 9);
    assert!(keeping::script_path(&folder).exists());
    assert_eq!(
        current(&world.pool, &world.tools.subtitles, 2, 7, 9)
            .await
            .unwrap(),
        Some((kept, folder.clone()))
    );
    assert!(
        crate::subtitles::unstyled(&world.pool, Some(1))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        remove(&world.pool, &world.tools.subtitles, 2)
            .await
            .unwrap()
    );
    assert!(!folder.exists());
    assert!(
        current(&world.pool, &world.tools.subtitles, 2, 7, 9)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !remove(&world.pool, &world.tools.subtitles, 2)
            .await
            .unwrap()
    );
    assert_eq!(
        crate::subtitles::unstyled(&world.pool, Some(1))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn saving_writes_fonts_as_they_come_and_clears_saves_left_half_done() {
    let world = world().await;
    let styled = world.tools.subtitles.join("styled");
    let left = styled.join(".123.part");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("font0"), b"half").unwrap();
    let mut saving = Saving::start(&world.tools.subtitles).await.unwrap();
    assert!(!left.exists());
    saving.font(b"\x00\x01\x00\x00a font").await.unwrap();
    let partial: Vec<std::path::PathBuf> = std::fs::read_dir(&styled)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(partial.len(), 1, "{partial:?}");
    assert_eq!(
        std::fs::read(partial[0].join("font0")).unwrap(),
        b"\x00\x01\x00\x00a font"
    );
    // Dropped before it's finished: nothing left behind.
    drop(saving);
    assert_eq!(std::fs::read_dir(&styled).unwrap().count(), 0);
}
