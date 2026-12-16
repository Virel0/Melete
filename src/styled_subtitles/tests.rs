use std::collections::HashMap;

use serde_json::{Value, json};

use super::ass::tests::script;
use super::feed::testing::{Fake, Setup, start, xz};
use super::fit::tests::dialogue;
use super::*;

/// A TrueType font's first bytes, and something that isn't a font.
const FONT: &[u8] = b"\x00\x01\x00\x00a font";
const NOT_A_FONT: &[u8] = b"<html>not a font</html>";

/// The episode file 2 is.
const VIDEO: &str = "Frieren/Season 1/[Raw] Frieren - S01E02 (1080p).mkv";

pub(crate) struct World {
    pub pool: SqlitePool,
    pub tools: Tools,
    pub library: PathBuf,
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
        ffmpeg: "ffmpeg".into(),
        subtitles: dir.path().join("subtitles"),
        models: dir.path().join("models"),
        claims: Claims::default(),
    };
    World {
        pool,
        tools,
        library,
        _dir: dir,
    }
}

/// Writes the video's own English subtitles beside it: `lines` moved by `offset`.
pub(crate) fn subtitles_beside(world: &World, lines: &[(f64, f64)], offset: f64) {
    let time = |t: f64| {
        let ms = (t * 1000.0).round() as u64;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    let srt: String = lines
        .iter()
        .enumerate()
        .map(|(n, (s, e))| {
            format!(
                "{}\n{} --> {}\nLine {n}\n\n",
                n + 1,
                time(s + offset),
                time(e + offset)
            )
        })
        .collect();
    let path = world.library.join(VIDEO.replace(".mkv", ".en.srt"));
    std::fs::write(path, srt).unwrap();
}

/// A subtitle attachment of the release.
fn track(id: u64, language: &str) -> Value {
    json!({"id": id, "type": "subtitle", "url": format!("attach/{id}.xz"),
           "info": {"lang": language, "codec": "ASS", "name": "Full"}})
}

/// A font attachment of the release.
fn font(id: u64, name: &str) -> Value {
    json!({"id": id, "type": "attachment", "url": format!("attach/{id}.xz"), "info": {"name": name}})
}

/// A fake feed with release 1 named for episode 2 and release 2 for episode 3; release 1's file
/// carries `attachments`, served from `files`.
pub(crate) async fn feed(attachments: Value, files: &[(u64, Vec<u8>)]) -> Fake {
    start(Setup {
        searches: vec![(
            "Frieren 02".into(),
            json!([
                {"id": 2, "title": "[Group] Frieren - 03 (1080p)", "status": "complete"},
                {"id": 1, "title": "[Group] Frieren - 02 (1080p) [ABCD1234]", "status": "complete"}
            ]),
        )],
        releases: HashMap::from([
            (1, json!({"files": [
                {"filename": "[Group] Frieren - 02 (1080p) [ABCD1234].mkv", "attachments": attachments}
            ]})),
            (2, json!({"files": [
                {"filename": "[Group] Frieren - 03 (1080p).mkv", "attachments": [track(30, "eng")]}
            ]})),
        ]),
        files: files
            .iter()
            .map(|(id, bytes)| (format!("/attach/{id}.xz"), xz(bytes)))
            .collect(),
    })
    .await
}

#[tokio::test]
async fn keeps_styled_subtitles_that_fit_moved_to_the_video_with_their_fonts() {
    let world = world().await;
    let lines = dialogue(101);
    subtitles_beside(&world, &lines, 2.5);
    let fake = feed(
        json!([
            track(10, "eng"),
            font(20, "Some Sans.ttf"),
            font(21, "Fake.ttf")
        ]),
        &[
            (10, script(&lines).into_bytes()),
            (20, FONT.to_vec()),
            (21, NOT_A_FONT.to_vec()),
        ],
    )
    .await;
    assert_eq!(find(&world.tools, &fake.feed(), 2).await, Outcome::Kept);
    // Episode 3's release was never asked about.
    assert_eq!(
        fake.asked(),
        [
            "search Frieren 02",
            "search Sousou no Frieren 02",
            "release 1",
            "get /attach/10.xz",
            "get /attach/20.xz",
            "get /attach/21.xz"
        ]
    );
    let (kept, folder) = current(&world.pool, &world.tools.subtitles, 2, 7, 9)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.language, "en");
    assert_eq!(kept.source, "127.0.0.1");
    assert_eq!(kept.release, "[Group] Frieren - 02 (1080p) [ABCD1234]");
    assert_eq!(kept.fitted_by, "subtitles");
    assert_eq!(kept.pieces.len(), 1);
    assert!((kept.pieces[0].offset - 2.5).abs() < 0.01, "{kept:?}");
    assert_eq!(
        kept.fonts,
        [KeptFont {
            file_name: "Some Sans.ttf".into(),
            mime_type: "font/ttf".into(),
            size: FONT.len() as u64,
        }]
    );
    assert_eq!(std::fs::read(font_path(&folder, 0)).unwrap(), FONT);
    let moved = ass::read(&std::fs::read(script_path(&folder)).unwrap()).unwrap();
    for ((s, _), (m, _)) in lines.iter().zip(moved.spoken()) {
        assert!((m - s - 2.5).abs() < 0.011, "{s} → {m}");
    }
    // It's no longer an episode without styled subtitles; nothing went into the library.
    assert!(
        crate::subtitles::unstyled(&world.pool, Some(1))
            .await
            .unwrap()
            .is_empty()
    );
    let beside = std::fs::read_dir(world.library.join("Frieren/Season 1"))
        .unwrap()
        .count();
    assert_eq!(beside, 2, "the video and its own subtitles");
}

#[tokio::test]
async fn another_episodes_subtitles_named_for_this_one_are_refused_and_nothing_kept() {
    let world = world().await;
    subtitles_beside(&world, &dialogue(101), 0.0);
    let fake = feed(
        json!([track(10, "eng"), font(20, "Some Sans.ttf")]),
        &[
            (10, script(&dialogue(202)).into_bytes()),
            (20, FONT.to_vec()),
        ],
    )
    .await;
    let Outcome::Refused(why) = find(&world.tools, &fake.feed(), 2).await else {
        panic!("kept");
    };
    assert!(
        why.starts_with("nothing found fits: the closest fit lines up"),
        "{why}"
    );
    assert!(
        !fake.asked().contains(&"get /attach/20.xz".to_owned()),
        "no fonts fetched"
    );
    assert!(
        current(&world.pool, &world.tools.subtitles, 2, 7, 9)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!world.tools.subtitles.join("styled").join("2-7-9").exists());
}

#[tokio::test]
async fn subtitles_that_arent_a_styled_script_are_refused() {
    let world = world().await;
    let lines = dialogue(101);
    subtitles_beside(&world, &lines, 0.0);
    let plain = script(&lines)
        .replace("{\\pos(960,100)}", "")
        .replace("{\\an8\\fad(200,200)}", "")
        .replace(",Sign,", ",Default,");
    let fake = feed(json!([track(10, "eng")]), &[(10, plain.into_bytes())]).await;
    let Outcome::Refused(why) = find(&world.tools, &fake.feed(), 2).await else {
        panic!("kept");
    };
    assert!(why.contains("aren't styled"), "{why}");
}

#[tokio::test]
async fn releases_named_for_another_episode_are_never_fetched() {
    let world = world().await;
    subtitles_beside(&world, &dialogue(101), 0.0);
    let fake = start(Setup {
        searches: vec![(
            "Frieren 02".into(),
            json!([{"id": 2, "title": "[Group] Frieren - 12 (1080p)", "status": "complete"}]),
        )],
        ..Setup::default()
    })
    .await;
    let Outcome::Refused(why) = find(&world.tools, &fake.feed(), 2).await else {
        panic!("kept");
    };
    assert!(
        why.starts_with("the feed has no styled subtitles named for this episode"),
        "{why}"
    );
    assert!(
        fake.asked().iter().all(|a| a.starts_with("search ")),
        "{:?}",
        fake.asked()
    );
}

#[tokio::test]
async fn without_the_episodes_own_subtitles_or_speech_nothing_is_asked() {
    let world = world().await;
    let fake = feed(
        json!([track(10, "eng")]),
        &[(10, script(&dialogue(101)).into_bytes())],
    )
    .await;
    let Outcome::Refused(why) = find(&world.tools, &fake.feed(), 2).await else {
        panic!("kept");
    };
    assert!(
        why.starts_with("the episode has no plain subtitles"),
        "{why}"
    );
    assert!(fake.asked().is_empty());
}

#[tokio::test]
async fn with_no_feed_address_set_nothing_is_asked() {
    let world = world().await;
    let lines = dialogue(101);
    subtitles_beside(&world, &lines, 0.0);
    let fake = feed(
        json!([track(10, "eng")]),
        &[(10, script(&lines).into_bytes())],
    )
    .await;
    assert_eq!(ask(&world.pool, &[2]).await.unwrap(), [2]);
    assert!(
        ask(&world.pool, &[2]).await.unwrap().is_empty(),
        "already waiting"
    );
    run(world.tools.clone(), vec![2]).await;
    let asks = asks_for_series(&world.pool, 1).await.unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].state, "refused");
    assert_eq!(
        asks[0].reason.as_deref(),
        Some("no styled subtitles feed address is set")
    );
    assert!(fake.asked().is_empty());
}

#[tokio::test]
async fn tracks_are_tried_in_the_languages_people_chose_then_english() {
    let world = world().await;
    let lines = dialogue(101);
    subtitles_beside(&world, &lines, 0.0);
    let user = crate::auth::testing::user(&world.pool, "alice", false).await;
    sqlx::query(
        "INSERT INTO user_kind_languages (user_id, kind, audio_languages, subtitle_languages,
             subtitle_mode, updated_at) VALUES (?, 'anime', '[\"ja\"]', '[\"pt-BR\", \"fr\"]', 'always', 0)",
    )
    .bind(user.id)
    .execute(&world.pool)
    .await
    .unwrap();
    let wanted: Vec<String> = wanted_languages(&world.pool)
        .await
        .unwrap()
        .iter()
        .map(crate::languages::Language::code)
        .collect();
    assert_eq!(wanted, ["pt-BR", "fr", "en"]);
    // Portuguese with no region doesn't stand in for Brazilian; German wasn't chosen.
    let fake = feed(
        json!([
            track(10, "eng"),
            track(11, "ger"),
            track(12, "fre"),
            track(13, "por")
        ]),
        &[
            (10, script(&lines).into_bytes()),
            (12, script(&lines).into_bytes()),
        ],
    )
    .await;
    assert_eq!(find(&world.tools, &fake.feed(), 2).await, Outcome::Kept);
    let gets: Vec<String> = fake
        .asked()
        .into_iter()
        .filter(|a| a.starts_with("get"))
        .collect();
    assert_eq!(gets, ["get /attach/12.xz"]);
    let (kept, _) = current(&world.pool, &world.tools.subtitles, 2, 7, 9)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.language, "fr");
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
