use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use sqlx::SqlitePool;

use super::testing::{PAUSE, Tones, length, run, shelf};
use super::*;

/// What's kept of chapter `chapter`.
async fn kept(pool: &SqlitePool, chapter: i64) -> Vec<Kept> {
    let kept: Option<String> =
        sqlx::query_scalar("SELECT sentences FROM read_along_chapters WHERE chapter = ?")
            .bind(chapter)
            .fetch_optional(pool)
            .await
            .unwrap();
    kept.map_or_else(Vec::new, |k| serde_json::from_str(&k).unwrap())
}

async fn counts(pool: &SqlitePool) -> (i64, i64) {
    sqlx::query_as("SELECT sentences, timed FROM read_along")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A loader that must not be used.
fn unused(_: Model, _: usize) -> anyhow::Result<Arc<Tones>> {
    anyhow::bail!("nothing was due, so no model should be loaded")
}

#[tokio::test]
async fn an_audiobook_is_heard_once_and_its_sentences_placed() {
    let root = tempfile::tempdir().unwrap();
    let (pool, starts) = shelf(root.path()).await;
    let tones = Arc::new(Tones::default());
    assert_eq!(run(&pool, &tones).await, 1);
    // The two headings aren't read aloud.
    assert_eq!(counts(&pool).await, (8, 6));
    let (first, second) = (kept(&pool, 0).await, kept(&pool, 1).await);
    // Block, characters and part: the second sentence of the first paragraph starts after the
    // first and a space.
    assert_eq!(
        (first[0].0, first[0].1, first[0].2, first[0].3),
        (1, 0, 68, 0)
    );
    assert_eq!((first[1].0, first[1].1, first[1].3), (1, 69, 0));
    assert_eq!((first[2].0, second[0].0, second[0].3), (2, 1, 1));
    for (k, sentence) in first.iter().chain(&second).enumerate() {
        assert!(
            (sentence.4 - starts[k]).abs() < 0.05,
            "{k}: {sentence:?} {}",
            starts[k]
        );
        assert!(
            (sentence.5 - starts[k] - length(k)).abs() < 0.3,
            "{k}: {sentence:?}"
        );
    }
    // Once is enough, until a file changes.
    let ffmpeg = Path::new("ffmpeg");
    assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 0);
    // A new ebook file is matched to what was heard, without the model.
    sqlx::query("UPDATE book_editions SET modified_at = 2 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 1);
    // A new recording is heard again.
    sqlx::query("UPDATE book_editions SET modified_at = 2 WHERE id = 2")
        .execute(&pool)
        .await
        .unwrap();
    let before = tones.blocks.load(Ordering::SeqCst);
    // The old file's times are gone as soon as that starts, not when it's done.
    let model = wanted(&pool).await.unwrap().unwrap().id;
    let new = hearing::due(&pool, model).await.unwrap();
    let stopped = hearing::hear(
        &pool,
        &tones,
        ffmpeg,
        (&new[0], model),
        &|| false,
        &|| async { false },
    );
    assert_eq!(stopped.await.unwrap(), hearing::Outcome::Stopped);
    assert_eq!(kept(&pool, 0).await, []);
    assert_eq!(run(&pool, &tones).await, 1);
    assert_eq!(tones.blocks.load(Ordering::SeqCst), before * 2);
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM audiobook_lines WHERE text > ''")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(lines, 6, "what was heard before is gone");
}

#[tokio::test]
async fn the_larger_model_hears_again_what_the_small_one_heard() {
    let root = tempfile::tempdir().unwrap();
    let (pool, _) = shelf(root.path()).await;
    let ffmpeg = Path::new("ffmpeg");
    let tones = Arc::new(Tones::default());
    run(&pool, &tones).await;
    sqlx::query("UPDATE settings SET value = 'large' WHERE name = 'MELETE_LOCAL_AI_READ_ALONG'")
        .execute(&pool)
        .await
        .unwrap();
    let id = wanted(&pool).await.unwrap().unwrap().id;
    let due = hearing::due(&pool, id).await.unwrap();
    assert_eq!(due.len(), 1);
    // The small one's times are used until it has.
    let stop = hearing::hear(&pool, &tones, ffmpeg, (&due[0], id), &|| false, &|| async {
        false
    });
    assert_eq!(stop.await.unwrap(), hearing::Outcome::Stopped);
    assert_eq!(kept(&pool, 0).await.len(), 3);
    run(&pool, &tones).await;
    // Going back to the small one hears nothing again.
    sqlx::query("UPDATE settings SET value = 'small' WHERE name = 'MELETE_LOCAL_AI_READ_ALONG'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 0);
}

#[tokio::test]
async fn hearing_carries_on_where_it_stopped() {
    let root = tempfile::tempdir().unwrap();
    let (pool, starts) = shelf(root.path()).await;
    let tones = Arc::new(Tones::default());
    run(&pool, &tones).await;
    let whole = (kept(&pool, 0).await, kept(&pool, 1).await);
    // As if stopped in the second part, after its first sentence.
    let stopped = starts[3] + length(3) + PAUSE / 2.0;
    sqlx::query("DELETE FROM read_along")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM audiobook_lines WHERE part = 1 AND end_seconds > ?")
        .bind(stopped)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE audiobook_hearing SET state = 'hearing', part = 1, seconds = ?")
        .bind(stopped)
        .execute(&pool)
        .await
        .unwrap();
    let before = tones.blocks.load(Ordering::SeqCst);
    assert_eq!(run(&pool, &tones).await, 1);
    assert_eq!(tones.blocks.load(Ordering::SeqCst), before + 1);
    let again = (kept(&pool, 0).await, kept(&pool, 1).await);
    assert_eq!(again.0, whole.0);
    for (a, b) in again.1.iter().zip(&whole.1) {
        assert!((a.4 - b.4).abs() < 0.05, "{a:?} {b:?}");
    }
    assert_eq!(again.1.len(), whole.1.len());
}

#[tokio::test]
async fn a_part_longer_than_its_file_was_guessed_to_be_keeps_its_times() {
    let root = tempfile::tempdir().unwrap();
    let (pool, starts) = shelf(root.path()).await;
    sqlx::query("UPDATE book_audio_parts SET duration_seconds = 3")
        .execute(&pool)
        .await
        .unwrap();
    run(&pool, &Arc::new(Tones::default())).await;
    let all = [kept(&pool, 0).await, kept(&pool, 1).await].concat();
    assert_eq!(all.len(), 6);
    for (k, sentence) in all.iter().enumerate() {
        assert_eq!(sentence.3, k / 3);
        assert!((sentence.4 - starts[k]).abs() < 0.05, "{k}: {sentence:?}");
    }
}

#[tokio::test]
async fn whats_not_wanted_or_cant_be_heard_is_left() {
    let root = tempfile::tempdir().unwrap();
    let (pool, _) = shelf(root.path()).await;
    let ffmpeg = Path::new("ffmpeg");
    for (name, value) in [
        ("MELETE_LOCAL_AI_READ_ALONG", "off"),
        ("MELETE_LOCAL_AI", "off"),
    ] {
        sqlx::query("UPDATE settings SET value = ? WHERE name = ?")
            .bind(value)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 0);
        sqlx::query("UPDATE settings SET value = iif(name = 'MELETE_LOCAL_AI', 'on', 'small')")
            .execute(&pool)
            .await
            .unwrap();
    }
    // An audiobook without its ebook has nothing to be matched to.
    sqlx::query("UPDATE book_editions SET missing_since = 3 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 0);
    sqlx::query("UPDATE book_editions SET missing_since = NULL")
        .execute(&pool)
        .await
        .unwrap();
    // A broken file is noted, and not tried again at once.
    std::fs::write(root.path().join("lamp/2.wav"), b"not audio").unwrap();
    assert_eq!(run(&pool, &Arc::new(Tones::default())).await, 0);
    let (state, error): (String, Option<String>) =
        sqlx::query_as("SELECT state, error FROM audiobook_hearing")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(state, "failed");
    assert!(error.is_some());
    assert_eq!(make_all(&pool, ffmpeg, unused, || false).await.unwrap(), 0);
}

#[tokio::test]
async fn a_recording_of_another_text_gets_no_times() {
    let root = tempfile::tempdir().unwrap();
    let (pool, _) = shelf(root.path()).await;
    let page = r#"<html><body><p>It was the custom of the house to dine at eight, and the Colonel disliked fish.</p><p>Nobody at the table had ever been to sea.</p></body></html>"#;
    let opf = br#"<package version="3.0"><metadata/><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>"#;
    crate::books::archive::testing::zip(
        &root.path().join("lamp.epub"),
        &[
            (
                "META-INF/container.xml",
                br#"<container><rootfiles><rootfile full-path="b.opf"/></rootfiles></container>"#,
            ),
            ("b.opf", opf),
            ("a.xhtml", page.as_bytes()),
            ("b.xhtml", page.as_bytes()),
        ],
    );
    assert_eq!(run(&pool, &Arc::new(Tones::default())).await, 1);
    assert_eq!(counts(&pool).await, (4, 0));
    assert_eq!(kept(&pool, 0).await, []);
    // It's known now, and not worked out again.
    assert_eq!(
        make_all(&pool, Path::new("ffmpeg"), unused, || false)
            .await
            .unwrap(),
        0
    );
}
