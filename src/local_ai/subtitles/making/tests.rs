use std::path::Path;
use std::sync::Arc;

use sqlx::SqlitePool;

use super::super::CHUNK;
use super::*;

/// Hears speech wherever the sound is loud, the language as French, and one line over all
/// the speech it's given, saying which language it was read in.
struct Loud;

impl Listener for Loud {
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        Ok(samples
            .chunks(CHUNK)
            .map(|chunk| {
                let power = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
                if power.sqrt() > 0.05 { 0.9 } else { 0.0 }
            })
            .collect())
    }

    fn languages(&self) -> Vec<&'static str> {
        vec!["en", "fr"]
    }

    fn language(&self, _: &[f32]) -> anyhow::Result<usize> {
        Ok(1)
    }

    fn cues(&self, joined: &Joined, language: usize) -> anyhow::Result<Vec<Cue>> {
        let seconds = joined.samples.len() as f32 / RATE as f32;
        let (start, end) = joined.placed(0.0, seconds);
        let said = format!("said in {}", self.languages()[language]);
        Ok(Cue::new(start, end, &said).into_iter().collect())
    }
}

/// `seconds` of silence with a loud tone from `from` to `to` seconds.
fn tone(seconds: f64, from: f64, to: f64) -> Vec<f32> {
    (0..(seconds * RATE as f64) as usize)
        .map(|i| {
            let t = i as f64 / RATE as f64;
            if (from..to).contains(&t) {
                (0.5 * (t * 440.0 * std::f64::consts::TAU).sin()) as f32
            } else {
                0.0
            }
        })
        .collect()
}

#[test]
fn lines_are_placed_where_the_speech_was_and_the_language_heard_once() {
    let samples = tone(20.0, 2.0, 4.0);
    let (cues, used, language) = listen(&Loud, &samples, true, None).unwrap();
    assert_eq!(used, samples.len());
    assert_eq!(language, Some(1));
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].text, "said in fr");
    assert!((cues[0].start - 1.8).abs() < 0.04, "{cues:?}");
    assert!((cues[0].end - 4.2).abs() < 0.04, "{cues:?}");
    // A language already known is kept.
    let (cues, _, language) = listen(&Loud, &samples, true, Some(0)).unwrap();
    assert_eq!((cues[0].text.as_str(), language), ("said in en", Some(0)));
}

#[test]
fn speech_running_on_past_the_audio_read_so_far_waits_for_the_rest() {
    let samples = tone(20.0, 2.0, 4.0)
        .into_iter()
        .chain(tone(10.0, 6.0, 10.0))
        .collect::<Vec<_>>();
    let (cues, used, _) = listen(&Loud, &samples, false, None).unwrap();
    // The speech from 26 s runs to the end: kept back, room and all, for the next read.
    assert_eq!(cues.len(), 1);
    assert!((cues[0].end - 4.2).abs() < 0.04, "{cues:?}");
    assert!((used as f64 / RATE as f64 - 25.8).abs() < 0.04, "{used}");
    // At the end of the audio, it's read.
    let (cues, used, _) = listen(&Loud, &samples, true, None).unwrap();
    assert_eq!(used, samples.len());
    assert!((cues[0].end - 30.0).abs() < 0.04, "{cues:?}");
    // Speech filling all of it is read whole rather than kept back for ever.
    let (cues, used, _) = listen(&Loud, &tone(5.0, 0.0, 5.0), false, None).unwrap();
    assert_eq!((cues.len(), used), (1, 5 * RATE));
}

/// A movies library at `root` with the local AI and the small model's subtitles on.
async fn library(root: &Path) -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', ?)")
        .bind(root.to_string_lossy())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
             ('MELETE_LOCAL_AI_SUBTITLES', 'small', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Adds a movie whose file `id` is `rel_path`, with ffprobe's `audio` and `subtitles`.
async fn video(pool: &SqlitePool, id: i64, rel_path: &str, audio: &str, subtitles: &str) {
    let info = format!(
        r#"{{"container": null, "duration_seconds": null, "bit_rate": null, "video": [],
            "audio": [{audio}], "subtitles": [{subtitles}]}}"#
    );
    sqlx::query(
        "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (?1, 1, ?2, ?2, 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (?1, 1, ?2, 5, 1, ?1, 1, 1);
         INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
             VALUES (?1, 5, 1, 1, ?3)",
    )
    .bind(id)
    .bind(rel_path)
    .bind(info)
    .execute(pool)
    .await
    .unwrap();
}

const ENGLISH: &str = r#"{"index": 0, "codec": "pcm_s16le", "profile": null, "channels": 1,
    "channel_layout": null, "language": "eng", "title": null, "default": true}"#;
const UNTAGGED: &str = r#"{"index": 0, "codec": "pcm_s16le", "profile": null, "channels": 1,
    "channel_layout": null, "language": null, "title": null, "default": false}"#;
const SUBRIP: &str = r#"{"index": 1, "codec": "subrip", "language": "eng", "title": null,
    "default": false, "forced": false, "text": true}"#;

async fn due_ids(pool: &SqlitePool, model: &str) -> Vec<i64> {
    due(pool, model)
        .await
        .unwrap()
        .iter()
        .map(|d| d.file_id)
        .collect()
}

async fn outcome(pool: &SqlitePool, id: i64) -> Option<(String, Option<String>, i64)> {
    sqlx::query_as("SELECT outcome, language, cues FROM machine_subtitles WHERE file_id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn only_videos_with_speech_to_read_and_no_subtitles_are_due() {
    let pool = library(Path::new("/path/to/movies")).await;
    video(&pool, 1, "a.mkv", ENGLISH, "").await;
    video(&pool, 2, "b.mkv", ENGLISH, SUBRIP).await;
    video(&pool, 3, "c.mkv", "", "").await;
    video(&pool, 4, "d.mkv", UNTAGGED, "").await;
    video(&pool, 5, "e.mkv", ENGLISH, "").await;
    video(&pool, 6, "f.mkv", ENGLISH, "").await;
    sqlx::raw_sql(
        "INSERT INTO opensubtitles_fetched (file_id, size, modified_at, language,
             subtitle_file_id, hearing_impaired, fetched_at) VALUES (5, 5, 1, 'en', 1, 0, 0);
         UPDATE media_files SET missing_since = 9 WHERE id = 6;",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(due_ids(&pool, "small-1").await, [4, 1]);

    let keep_as = |id: i64, outcome: &'static str, model: Option<&'static str>, at: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT OR REPLACE INTO machine_subtitles (file_id, size, modified_at, outcome,
                     model, language, cues, error, made_at)
                 VALUES (?, 5, 1, ?, ?, CASE WHEN ? = 'made' THEN 'en' END,
                     CASE WHEN ? = 'made' THEN 3 ELSE 0 END,
                     CASE WHEN ? = 'failed' THEN 'broken' END, ?)",
            )
            .bind(id)
            .bind(outcome)
            .bind(model)
            .bind(outcome)
            .bind(outcome)
            .bind(outcome)
            .bind(at)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    let now = crate::db::unix_now();
    // Made by another model: due again with this one. Beside: never.
    keep_as(1, "made", Some("large-1"), now).await;
    keep_as(4, "beside", None, now).await;
    assert_eq!(due_ids(&pool, "small-1").await, [1]);
    assert!(due_ids(&pool, "large-1").await.is_empty());
    // A failure is tried again after a week; silence isn't.
    keep_as(1, "failed", Some("small-1"), now).await;
    assert!(due_ids(&pool, "small-1").await.is_empty());
    keep_as(1, "failed", Some("small-1"), now - 8 * 86_400).await;
    assert_eq!(due_ids(&pool, "small-1").await, [1]);
    keep_as(1, "silent", Some("small-1"), now - 8 * 86_400).await;
    assert!(due_ids(&pool, "small-1").await.is_empty());
    // A changed file is due again, once probed as it is now.
    sqlx::raw_sql(
        "UPDATE media_files SET size = 6 WHERE id = 1;
         UPDATE media_probes SET size = 6 WHERE file_id = 1;",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(due_ids(&pool, "small-1").await, [1]);
}

/// Writes `samples` (16 kHz) as a WAV file at `path` with ffmpeg.
fn wav(path: &Path, samples: &[f32]) {
    let raw = path.with_extension("raw");
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
        .collect();
    std::fs::write(&raw, bytes).unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "s16le", "-ar", "16000", "-ac", "1", "-i",
        ])
        .arg(&raw)
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::remove_file(raw).unwrap();
}

/// A loader that must not be used.
fn unused(_: Model, _: usize) -> anyhow::Result<Loud> {
    anyhow::bail!("nothing was due, so no model should be loaded")
}

#[tokio::test]
async fn subtitles_are_made_kept_once_and_forgotten_when_the_file_changes() {
    let (root, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let pool = library(root.path()).await;
    wav(&root.path().join("talk.wav"), &tone(12.0, 2.0, 5.0));
    wav(&root.path().join("quiet.wav"), &tone(3.0, 0.0, 0.0));
    std::fs::write(root.path().join("broken.wav"), b"not audio").unwrap();
    video(&pool, 1, "talk.wav", ENGLISH, "").await;
    video(&pool, 2, "quiet.wav", ENGLISH, "").await;
    video(&pool, 3, "broken.wav", ENGLISH, "").await;
    let subtitles = data.path().join("subtitles");
    let ffmpeg = Path::new("ffmpeg");
    let loaded = |model: Model, threads| {
        assert_eq!((model.id, threads > 0), ("speech-to-text-tiny-1", true));
        Ok(Loud)
    };

    let made = make_all(&pool, &subtitles, ffmpeg, loaded, || false).await;
    assert_eq!(made.unwrap(), 1);
    assert_eq!(
        outcome(&pool, 1).await,
        Some(("made".into(), Some("en".into()), 1))
    );
    assert_eq!(outcome(&pool, 2).await, Some(("silent".into(), None, 0)));
    assert_eq!(outcome(&pool, 3).await.unwrap().0, "failed");
    let file = path(&subtitles, 1, 5, 1);
    let vtt = std::fs::read_to_string(&file).unwrap();
    assert!(vtt.starts_with("WEBVTT\n\nNOTE Made by speech to text (speech-to-text-tiny-1)"));
    let line = vtt.lines().find(|l| l.contains("-->")).unwrap();
    let seconds = |t: &str| -> f64 {
        let parts: Vec<f64> = t.split(':').map(|p| p.parse().unwrap()).collect();
        parts[0] * 3600.0 + parts[1] * 60.0 + parts[2]
    };
    let (start, end) = line.split_once(" --> ").unwrap();
    assert!((seconds(start) - 1.8).abs() < 0.05, "{line}");
    assert!((seconds(end) - 5.2).abs() < 0.05, "{line}");
    // The track is tagged English, so it's read as English, not as heard.
    assert!(vtt.contains("\nsaid in en\n"), "{vtt}");

    // Nothing is due now, so the model isn't loaded.
    assert_eq!(
        make_all(&pool, &subtitles, ffmpeg, unused, || false)
            .await
            .unwrap(),
        0
    );

    // The file changes: what was made for it goes.
    sqlx::query("UPDATE media_files SET modified_at = 2 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(forget_outdated(&pool, &subtitles).await.unwrap(), 1);
    assert!(!file.exists());
    assert_eq!(outcome(&pool, 1).await, None);
}

#[tokio::test]
async fn a_video_with_subtitles_beside_it_gets_none_and_needs_no_model() {
    let (root, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let pool = library(root.path()).await;
    wav(&root.path().join("talk.wav"), &tone(4.0, 1.0, 3.0));
    std::fs::write(
        root.path().join("talk.en.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    )
    .unwrap();
    video(&pool, 1, "talk.wav", ENGLISH, "").await;
    let subtitles = data.path().join("subtitles");
    let made = make_all(&pool, &subtitles, Path::new("ffmpeg"), unused, || false).await;
    assert_eq!(made.unwrap(), 0);
    assert_eq!(outcome(&pool, 1).await, Some(("beside".into(), None, 0)));
    assert!(due_ids(&pool, "speech-to-text-1").await.is_empty());
}

#[tokio::test]
async fn nothing_is_made_or_loaded_while_subtitles_or_the_local_ai_are_off() {
    let (root, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let pool = library(root.path()).await;
    wav(&root.path().join("talk.wav"), &tone(4.0, 1.0, 3.0));
    video(&pool, 1, "talk.wav", ENGLISH, "").await;
    let subtitles = data.path().join("subtitles");
    for (name, value) in [
        ("MELETE_LOCAL_AI_SUBTITLES", "off"),
        ("MELETE_LOCAL_AI", "off"),
    ] {
        sqlx::query("UPDATE settings SET value = ? WHERE name = ?")
            .bind(value)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        let made = make_all(&pool, &subtitles, Path::new("ffmpeg"), unused, || false).await;
        assert_eq!(made.unwrap(), 0);
        assert_eq!(outcome(&pool, 1).await, None);
    }

    // Turned off while a video is read: it stops, and nothing is kept.
    let video = due(&pool, "speech-to-text-tiny-1").await.unwrap().remove(0);
    let heard = hear(
        Arc::new(Loud),
        Path::new("ffmpeg"),
        &video,
        &|| false,
        || async { false },
    )
    .await;
    assert_eq!(heard, Heard::Stopped);
    keep(&pool, &subtitles, &video, Some("x"), &heard)
        .await
        .unwrap();
    assert_eq!(outcome(&pool, 1).await, None);
}
