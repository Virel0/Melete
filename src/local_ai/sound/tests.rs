use std::path::Path;
use std::sync::{Arc, Mutex};

use sqlx::SqlitePool;

use super::making::{Due, Hearer, due, embed_all, keep};
use super::*;
use crate::local_ai::catalogue::{Model, SOUND_ENCODER};
use crate::local_ai::vectors::from_blob;

#[test]
fn a_track_is_read_in_its_middle_or_at_three_places_along_it() {
    assert_eq!(windows(None), [0.0]);
    assert_eq!(windows(Some(f64::NAN)), [0.0]);
    assert_eq!(windows(Some(4.0)), [0.0]);
    assert_eq!(windows(Some(10.0)), [0.0]);
    assert_eq!(windows(Some(20.0)), [5.0]);
    assert_eq!(windows(Some(29.0)), [9.5]);
    assert_eq!(windows(Some(40.0)), [5.0, 15.0, 25.0]);
    assert_eq!(windows(Some(240.0)), [55.0, 115.0, 175.0]);
}

#[test]
fn a_tracks_vector_is_the_mean_of_its_windows_at_unit_length() {
    let mean = mean(&[vec![1.0, 0.0], vec![0.0, 1.0]]).unwrap();
    let half = std::f32::consts::FRAC_1_SQRT_2;
    assert!((mean[0] - half).abs() < 1e-6 && (mean[1] - half).abs() < 1e-6);
    assert_eq!(super::mean(&[vec![0.6, 0.8]]), Some(vec![0.6, 0.8]));
    assert_eq!(super::mean(&[]), None);
    assert_eq!(super::mean(&[vec![1.0], vec![1.0, 0.0]]), None);
    assert_eq!(super::mean(&[vec![1.0, 0.0], vec![-1.0, 0.0]]), None);
}

/// A music library at `root` with search by sound and the local AI on.
async fn library(root: &Path) -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', ?)")
        .bind(root.to_string_lossy())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
             ('MELETE_LOCAL_AI_SOUND_SEARCH', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Adds track `id`, its file `rel_path`, playing `seconds` when known.
async fn track(pool: &SqlitePool, id: i64, rel_path: &str, seconds: Option<f64>) {
    sqlx::query(
        "INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, tagged, title, duration_seconds)
         VALUES (?1, 1, ?2, 5, 1, 1, 1, 1, ?2, ?3)",
    )
    .bind(id)
    .bind(rel_path)
    .bind(seconds)
    .execute(pool)
    .await
    .unwrap();
}

async fn due_ids(pool: &SqlitePool, model: &str) -> Vec<i64> {
    due(pool, model)
        .await
        .unwrap()
        .iter()
        .map(|d| d.track_id)
        .collect()
}

/// What's kept for track `id`: its model, vector and error.
async fn kept(pool: &SqlitePool, id: i64) -> Option<(String, Option<Vec<f32>>, Option<String>)> {
    let row: Option<(String, Option<Vec<u8>>, Option<String>)> = sqlx::query_as(
        "SELECT model, vector, error FROM music_track_sound_vectors WHERE track_id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .unwrap();
    row.map(|(model, vector, error)| (model, vector.and_then(|v| from_blob(&v)), error))
}

#[tokio::test]
async fn tracks_are_due_once_per_file_and_model_and_failures_after_a_week() {
    let root = tempfile::tempdir().unwrap();
    let pool = library(root.path()).await;
    track(&pool, 1, "a.flac", Some(200.0)).await;
    track(&pool, 2, "b.flac", None).await;
    track(&pool, 3, "gone.flac", None).await;
    sqlx::query("UPDATE music_tracks SET missing_since = 9 WHERE id = 3")
        .execute(&pool)
        .await
        .unwrap();
    let all = due(&pool, "sound-1").await.unwrap();
    assert_eq!(
        all[1],
        Due {
            track_id: 1,
            size: 5,
            modified_at: 1,
            path: root.path().join("a.flac"),
            seconds: Some(200.0),
        }
    );
    assert_eq!(due_ids(&pool, "sound-1").await, [2, 1]);

    let first = &all[1];
    keep(&pool, "sound-1", first, Ok(&[0.6, 0.8]))
        .await
        .unwrap();
    assert_eq!(due_ids(&pool, "sound-1").await, [2]);
    assert_eq!(
        kept(&pool, 1).await,
        Some(("sound-1".into(), Some(vec![0.6, 0.8]), None))
    );
    // Another model reads it again.
    assert_eq!(due_ids(&pool, "sound-2").await, [2, 1]);
    // A failure waits a week; then it's tried again.
    keep(&pool, "sound-1", &all[0], Err("no audio"))
        .await
        .unwrap();
    assert_eq!(
        kept(&pool, 2).await,
        Some(("sound-1".into(), None, Some("no audio".into())))
    );
    assert!(due_ids(&pool, "sound-1").await.is_empty());
    sqlx::query("UPDATE music_track_sound_vectors SET made_at = made_at - 8 * 86400")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(due_ids(&pool, "sound-1").await, [2]);
    // A changed file is read again.
    sqlx::query("UPDATE music_tracks SET modified_at = 2 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(due_ids(&pool, "sound-1").await, [2, 1]);
    // So is one whose size changed though its time didn't.
    let now = due(&pool, "sound-1").await.unwrap().remove(1);
    keep(&pool, "sound-1", &now, Ok(&[0.6, 0.8])).await.unwrap();
    assert_eq!(due_ids(&pool, "sound-1").await, [2]);
    sqlx::query("UPDATE music_tracks SET size = 6 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(due_ids(&pool, "sound-1").await, [2, 1]);
}

/// Hears how loud each window is: a vector of its loudness and quiet, noting each window's
/// length and loudness.
#[derive(Default)]
struct Loudness {
    heard: Mutex<Vec<(usize, f32)>>,
}

impl Hearer for Loudness {
    fn embed(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
        let loud = power.sqrt();
        self.heard.lock().unwrap().push((samples.len(), loud));
        let length = (loud * loud + 0.01).sqrt();
        Ok(vec![loud / length, 0.1 / length])
    }
}

/// Writes `seconds` of sound at 48 kHz as FLAC at `path` with ffmpeg: a loud tone from `from`
/// to `to` seconds, silence elsewhere.
fn flac(path: &Path, seconds: f64, from: f64, to: f64) {
    let samples: Vec<u8> = (0..(seconds * RATE as f64) as usize)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            let s = if (from..to).contains(&t) {
                0.5 * (t * 440.0 * std::f64::consts::TAU).sin()
            } else {
                0.0
            };
            (s as f32).to_le_bytes()
        })
        .collect();
    let raw = path.with_extension("raw");
    std::fs::write(&raw, samples).unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "f32le", "-ar", "48000", "-ac", "1", "-i",
        ])
        .arg(&raw)
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::remove_file(raw).unwrap();
}

/// A loader that must not be used.
fn unused(_: usize) -> anyhow::Result<Loudness> {
    anyhow::bail!("nothing was due, so no model should be loaded")
}

#[tokio::test]
async fn each_track_is_read_at_its_windows_once_and_a_broken_one_noted() {
    let root = tempfile::tempdir().unwrap();
    let pool = library(root.path()).await;
    // Loud only from 15 to 25 seconds: of its three windows, only the middle one hears it.
    flac(&root.path().join("long.flac"), 40.0, 15.0, 25.0);
    flac(&root.path().join("short.flac"), 4.0, 0.0, 4.0);
    std::fs::write(root.path().join("broken.flac"), b"not audio").unwrap();
    track(&pool, 1, "long.flac", Some(40.0)).await;
    track(&pool, 2, "short.flac", None).await;
    track(&pool, 3, "broken.flac", Some(100.0)).await;
    // Its disk isn't there: it's left for next time, not noted as failed.
    track(&pool, 4, "elsewhere.flac", Some(100.0)).await;
    let load = |threads| {
        assert!(threads > 0);
        Ok(Loudness::default())
    };
    let ffmpeg = Path::new("ffmpeg");
    let made = embed_all(&pool, ffmpeg, &SOUND_ENCODER, load, || false).await;
    assert_eq!(made.unwrap(), 2);

    let (model, long, error) = kept(&pool, 1).await.unwrap();
    assert_eq!((model.as_str(), error), (SOUND_ENCODER.id, None));
    let long = long.unwrap();
    let length: f32 = long.iter().map(|x| x * x).sum();
    assert!((length - 1.0).abs() < 1e-5, "{long:?}");
    let short = kept(&pool, 2).await.unwrap().1.unwrap();
    // The short track is loud throughout; the long one in one window of three.
    assert!(short[0] > 0.9, "{short:?}");
    assert!((0.3..0.5).contains(&long[0]), "{long:?}");
    let (_, vector, error) = kept(&pool, 3).await.unwrap();
    assert!(vector.is_none() && !error.unwrap().is_empty());
    assert_eq!(kept(&pool, 4).await, None);

    // Nothing is due now but the missing file, which isn't read, so nothing new is kept.
    assert_eq!(due_ids(&pool, SOUND_ENCODER.id).await, [4]);
}

#[tokio::test]
async fn the_windows_read_are_ten_seconds_at_48_khz_where_they_should_be() {
    let root = tempfile::tempdir().unwrap();
    let pool = library(root.path()).await;
    flac(&root.path().join("long.flac"), 40.0, 15.0, 25.0);
    flac(&root.path().join("short.flac"), 4.0, 0.0, 4.0);
    track(&pool, 1, "long.flac", Some(40.0)).await;
    track(&pool, 2, "short.flac", Some(4.0)).await;
    let hearer = Arc::new(Loudness::default());
    let ffmpeg = Path::new("ffmpeg");
    for due in due(&pool, "sound-1").await.unwrap() {
        making::hear(&hearer, ffmpeg, &due).await.unwrap();
    }
    let heard = hearer.heard.lock().unwrap().clone();
    // Newest first: the short track whole, then the long one at 5, 15 and 25 seconds.
    assert_eq!(heard.len(), 4, "{heard:?}");
    assert!(
        (heard[0].0 as i64 - 4 * RATE as i64).abs() < 2000,
        "{heard:?}"
    );
    assert!(
        heard[1..].iter().all(|(len, _)| *len == LONGEST),
        "{heard:?}"
    );
    let loud: Vec<bool> = heard[1..].iter().map(|(_, loud)| *loud > 0.2).collect();
    assert_eq!(loud, [false, true, false], "{heard:?}");
}

#[tokio::test]
async fn nothing_is_read_or_loaded_while_search_by_sound_or_the_local_ai_is_off() {
    let root = tempfile::tempdir().unwrap();
    let pool = library(root.path()).await;
    flac(&root.path().join("short.flac"), 4.0, 0.0, 4.0);
    track(&pool, 1, "short.flac", None).await;
    let ffmpeg = Path::new("ffmpeg");
    assert!(on(&pool).await.unwrap());
    for (name, value) in [
        ("MELETE_LOCAL_AI_SOUND_SEARCH", "off"),
        ("MELETE_LOCAL_AI", "off"),
    ] {
        sqlx::query("UPDATE settings SET value = ? WHERE name = ?")
            .bind(value)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        assert!(!on(&pool).await.unwrap());
        let made = embed_all(&pool, ffmpeg, &SOUND_ENCODER, unused, || false).await;
        assert_eq!(made.unwrap(), 0);
        assert_eq!(kept(&pool, 1).await, None);
    }

    // On, with nothing due: the model isn't loaded.
    sqlx::query("UPDATE settings SET value = 'on'")
        .execute(&pool)
        .await
        .unwrap();
    let other = Model {
        id: "sound-done-1",
        ..SOUND_ENCODER
    };
    let first = due(&pool, other.id).await.unwrap().remove(0);
    keep(&pool, other.id, &first, Ok(&[1.0])).await.unwrap();
    let made = embed_all(&pool, ffmpeg, &other, unused, || false).await;
    assert_eq!(made.unwrap(), 0);
}
