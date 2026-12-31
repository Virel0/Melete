//! Finding recaps: from a chapter, and by matching the episodes before.

use super::super::fingerprint::tests::Noise;
use super::super::tests::write_audio;
use super::*;
use crate::db;

const RATE: usize = fingerprint::RATE as usize;

/// `from`..`to` seconds of `audio`.
fn cut(audio: &[f32], from: f64, to: f64) -> &[f32] {
    &audio[(from * RATE as f64) as usize..(to * RATE as f64) as usize]
}

struct Show {
    pool: SqlitePool,
    _dir: tempfile::TempDir,
}

/// Five 6-minute episodes of one season sharing a 40-second intro, each with its intro found,
/// and (from the second) story of its own after it:
/// 1. 20 seconds of its own, the intro, then its story;
/// 2. the same, with a story of its own;
/// 3. a recap of the second's story (three clips, with a moment of its own between each)
///    running straight into the intro, then its story;
/// 4. a cold open of its own instead, then the intro: no recap;
/// 5. no intro found, and a recap of the fourth's and the third's stories at its start.
async fn show(chapters: Option<&str>) -> Show {
    let dir = tempfile::tempdir().unwrap();
    let intro = Noise::new(70).tune(40.0);
    let stories: Vec<Vec<f32>> = (1..=5).map(|n| Noise::new(80 + n).tune(300.0)).collect();
    let own = |seed: u64, seconds: f64| Noise::new(seed).tune(seconds);
    let mut recap = cut(&stories[1], 30.0, 42.0).to_vec();
    recap.extend(own(91, 2.0));
    recap.extend_from_slice(cut(&stories[1], 100.0, 110.0));
    recap.extend(own(92, 2.0));
    recap.extend_from_slice(cut(&stories[1], 200.0, 212.0));
    // 38 seconds; the third's intro starts there.
    let mut later = cut(&stories[3], 50.0, 65.0).to_vec();
    later.extend(own(93, 3.0));
    later.extend_from_slice(cut(&stories[2], 150.0, 165.0));
    // 33 seconds, then the fifth's own start.
    let starts = [own(11, 20.0), own(12, 20.0), own(14, 30.0), own(15, 327.0)];
    let layout: [Vec<&[f32]>; 5] = [
        vec![&starts[0], &intro, &stories[0]],
        vec![&starts[1], &intro, &stories[1]],
        vec![&recap, &intro, cut(&stories[2], 0.0, 282.0)],
        vec![&starts[2], &intro, cut(&stories[3], 0.0, 290.0)],
        vec![&later, &starts[3]],
    ];
    for (n, parts) in layout.iter().enumerate() {
        let mut samples: Vec<f32> = parts.concat();
        Noise::new(n as u64 + 30).hiss(&mut samples, 0.02);
        write_audio(
            &dir.path().join(format!("S01E0{}.wav", n + 1)),
            &samples,
            false,
        );
    }
    let pool = db::open_in_memory().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '{}');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'S01E01.wav', 1, 1, 1, 1, 1, 1, 1),
             (2, 1, 'S01E02.wav', 1, 1, 1, 1, 2, 1, 1),
             (3, 1, 'S01E03.wav', 1, 1, 1, 1, 3, 1, 1),
             (4, 1, 'S01E04.wav', 1, 1, 1, 1, 4, 1, 1),
             (5, 1, 'S01E05.wav', 1, 1, 1, 1, 5, 1, 1);
         INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
             SELECT id, 1, 1, 0, '{{\"duration_seconds\": 360.0}}' FROM media_files;
         INSERT INTO media_segment_scans (file_id, size, modified_at, scanned_at, version)
             SELECT id, 1, 1, 0, 2 FROM media_files;
         INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds) VALUES
             (1, 'intro', 20.0, 60.0), (2, 'intro', 20.0, 60.0), (3, 'intro', 38.0, 78.0),
             (4, 'intro', 30.0, 70.0);",
        dir.path().display()
    )))
    .execute(&pool)
    .await
    .unwrap();
    if let Some(chapters) = chapters {
        sqlx::query("UPDATE media_probes SET chapters = ? WHERE file_id = 3")
            .bind(chapters)
            .execute(&pool)
            .await
            .unwrap();
    }
    Show { pool, _dir: dir }
}

async fn recaps(pool: &SqlitePool) -> Vec<(i64, f64, f64)> {
    sqlx::query_as(
        "SELECT file_id, start_seconds, end_seconds FROM media_segments WHERE kind = 'recap'
         ORDER BY file_id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn near(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 1.0
}

#[tokio::test]
async fn a_recap_of_the_episode_before_is_found_and_one_of_its_own_is_not() {
    let s = show(None).await;
    let found = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!(
        found,
        Found {
            scanned: 4,
            recaps: 2,
            failed: 0
        },
        "the first episode has none before it, and waits"
    );
    let kept = recaps(&s.pool).await;
    assert_eq!(kept.len(), 2, "{kept:?}");
    let (file, start, end) = kept[0];
    assert_eq!(file, 3);
    // From the start, straight into the intro, never over it.
    assert!(near(start, 0.0) && near(end, 38.0), "{start}-{end}");
    assert!(end <= 38.0, "{end}");
    let (file, start, end) = kept[1];
    assert_eq!(file, 5, "without an intro, at its start: {kept:?}");
    assert!(near(start, 0.0) && near(end, 33.0), "{start}-{end}");
    let third = Segment {
        start: kept[0].1,
        end: kept[0].2,
    };
    assert_eq!(of_file(&s.pool, 3).await.unwrap(), Some(third));
    assert_eq!(
        of_file(&s.pool, 4).await.unwrap(),
        None,
        "a cold open of its own"
    );

    // Each version once; again when its intro changes.
    let again = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!(again, Found::default());
    sqlx::query(
        "UPDATE media_segments SET end_seconds = 77.0 WHERE file_id = 3 AND kind = 'intro'",
    )
    .execute(&s.pool)
    .await
    .unwrap();
    let changed = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!((changed.scanned, changed.recaps), (1, 1));
    // A changed file's recap isn't served until it's looked at again.
    sqlx::query("UPDATE media_files SET size = 2 WHERE id = 3")
        .execute(&s.pool)
        .await
        .unwrap();
    assert_eq!(of_file(&s.pool, 3).await.unwrap(), None);
}

#[tokio::test]
async fn a_chapter_named_as_a_recap_is_the_recap_and_nothing_is_matched() {
    let chapters = r#"[{"start_seconds": 0.0, "end_seconds": 38.0, "title": "Recap - Episode 2"},
        {"start_seconds": 38.0, "end_seconds": 78.0, "title": "Opening"}]"#;
    let s = show(Some(chapters)).await;
    // Its audio unreadable: matching would fail on it.
    std::fs::write(s._dir.path().join("S01E03.wav"), b"not audio").unwrap();
    let found = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!(found.failed, 0, "the third wasn't decoded: {found:?}");
    let kept = recaps(&s.pool).await;
    assert!(kept.iter().all(|(file, _, _)| *file != 3), "{kept:?}");
    let error: Option<String> =
        sqlx::query_scalar("SELECT error FROM media_recap_scans WHERE file_id = 3")
            .fetch_one(&s.pool)
            .await
            .unwrap();
    assert_eq!(error, None, "looked at, by its chapters");
}

#[test]
fn a_recap_is_looked_for_around_the_intro_never_in_it() {
    let intro = Segment {
        start: 38.0,
        end: 78.0,
    };
    let looked = stretches(Some(intro), 1400.0);
    assert_eq!(
        looked,
        vec![
            (
                Segment {
                    start: 0.0,
                    end: 38.0
                },
                false
            ),
            (
                Segment {
                    start: 78.0,
                    end: 228.0
                },
                true
            )
        ]
    );
    // Too little before the intro to hold one.
    let early = Segment {
        start: 5.0,
        end: 95.0,
    };
    assert_eq!(stretches(Some(early), 1400.0).len(), 1);
    assert_eq!(
        stretches(None, 600.0),
        vec![(
            Segment {
                start: 0.0,
                end: 200.0
            },
            false
        )]
    );
}

#[test]
fn a_recap_overlapping_the_intro_keeps_only_what_is_outside_it() {
    let s = |start, end| Segment { start, end };
    let intro = Some(s(40.0, 120.0));
    assert_eq!(apart(s(0.0, 50.0), intro), Some(s(0.0, 40.0)));
    assert_eq!(apart(s(100.0, 160.0), intro), Some(s(120.0, 160.0)));
    assert_eq!(apart(s(0.0, 40.0), intro), Some(s(0.0, 40.0)), "touching");
    assert_eq!(apart(s(50.0, 100.0), intro), None, "within it");
    assert_eq!(apart(s(130.0, 160.0), intro), Some(s(130.0, 160.0)));
    assert_eq!(apart(s(0.0, 30.0), None), Some(s(0.0, 30.0)));
}

#[test]
fn clips_close_together_of_a_plausible_length_are_the_recap() {
    let s = |start, end| Segment { start, end };
    let stretch = s(0.0, 60.0);
    // Three clips with short gaps, and a lone one far after.
    let mut clips = vec![s(10.0, 16.0), s(1.5, 8.0), s(20.0, 30.0), s(55.0, 59.0)];
    let (recap, matched) = recap_in(&mut clips, stretch, false).unwrap();
    assert_eq!(recap, s(0.0, 30.0), "snapped to the start");
    assert!(near(matched, 22.5));
    // Too short together.
    assert_eq!(recap_in(&mut [s(5.0, 12.0)], stretch, false), None);
    // After an intro, only one that starts right after it.
    let after = s(100.0, 250.0);
    assert!(recap_in(&mut [s(105.0, 130.0)], after, true).is_some());
    assert_eq!(
        recap_in(&mut [s(160.0, 190.0)], after, true),
        None,
        "a flashback later on"
    );
    assert!(recap_in(&mut [s(160.0, 190.0)], s(100.0, 250.0), false).is_some());
}

#[test]
fn unrelated_audio_gives_no_clips() {
    let mine = fingerprint::fingerprint(&Noise::new(5).tune(60.0));
    let theirs = fingerprint::fingerprint(&Noise::new(6).tune(300.0));
    assert_eq!(clips(&mine, 0.0, &[&theirs]), Vec::new());
    // Silence in both isn't a clip either.
    let quiet = vec![0.0f32; RATE * 30];
    let mut earlier = fingerprint::fingerprint(&quiet);
    for hash in &mut earlier {
        if *hash == 0 {
            *hash = u32::MAX;
        }
    }
    assert_eq!(
        clips(&fingerprint::fingerprint(&quiet), 0.0, &[&earlier]),
        Vec::new()
    );
}

/// A drive that drops out says nothing about its files: they're listened to once it's back.
#[tokio::test]
async fn an_episode_that_doesnt_open_is_left_for_the_next_run() {
    let s = show(None).await;
    let at = |name: &str| s._dir.path().join(name);
    std::fs::rename(at("S01E03.wav"), at("away")).unwrap();
    let found = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!((found.scanned, found.failed), (3, 0));
    std::fs::rename(at("away"), at("S01E03.wav")).unwrap();
    let found = find_pending(&s.pool, Path::new("ffmpeg")).await.unwrap();
    assert_eq!((found.scanned, found.recaps, found.failed), (1, 1, 0));
}
