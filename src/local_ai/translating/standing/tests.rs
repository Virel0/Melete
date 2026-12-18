use super::super::{Ask, Translates, ask, translate_all};
use super::*;

/// "Translates" a line by writing it in capitals, and fails on one that says "broken".
struct Shouting;

impl Translates for Shouting {
    fn line(&self, text: &str) -> anyhow::Result<String> {
        anyhow::ensure!(!text.contains("broken"), "the model failed on purpose");
        Ok(text.to_uppercase())
    }
}

const FRENCH: &str =
    "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nBonjour\n\n00:00:03.000 --> 00:00:04.000\nle monde\n";
const BROKEN: &str = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nbroken\n";

/// A library with file 1 (size 5, time 1), the local AI and translation on, and alice and bob.
async fn library() -> (SqlitePool, i64, i64) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/nowhere');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'a.mkv', 'A', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (1, 1, 'a.mkv', 5, 1, 1, 1, 1);
         INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
             ('MELETE_LOCAL_AI_TRANSLATION', 'on', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob = crate::auth::testing::user(&pool, "bob", false).await.id;
    (pool, alice, bob)
}

fn asked<'a>(into: &'a str, vtt: &'a str) -> Ask<'a> {
    Ask {
        version: (1, 5, 1),
        track: "s2",
        from: "fr",
        into,
        vtt,
    }
}

async fn translate(pool: &SqlitePool, dir: &std::path::Path) {
    let load = |_, _| Ok(Shouting);
    translate_all(pool, dir, load, || false).await.unwrap();
}

#[tokio::test]
async fn a_translation_stands_waiting_then_made_with_its_lines() {
    let (pool, alice, bob) = library().await;
    let dir = tempfile::tempdir().unwrap();
    let everyone = Access::everything();
    ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap();
    follow(&pool, alice, (1, 5, 1), "en").await.unwrap();
    follow(&pool, alice, (1, 5, 1), "en").await.unwrap();

    let waiting = Translation {
        file: 1,
        track: None,
        from_track: "s2".into(),
        language: "en".into(),
        from_language: "fr".into(),
        state: "waiting".into(),
        error: None,
        lines_done: None,
        lines_total: None,
    };
    assert_eq!(
        of_file(&pool, (1, 5, 1)).await.unwrap(),
        std::slice::from_ref(&waiting)
    );
    assert_eq!(
        followed(&pool, alice, &everyone, i64::MAX).await.unwrap(),
        [waiting],
        "waiting, so followed whenever it was asked"
    );
    assert!(followed(&pool, bob, &everyone, 0).await.unwrap().is_empty());
    assert!(of_file(&pool, (1, 6, 1)).await.unwrap().is_empty());

    progress(&pool, (1, 5, 1), "en", (1, 2)).await.unwrap();
    let under_way = &of_file(&pool, (1, 5, 1)).await.unwrap()[0];
    assert_eq!(
        (under_way.lines_done, under_way.lines_total),
        (Some(1), Some(2))
    );

    translate(&pool, dir.path()).await;
    let made = &of_file(&pool, (1, 5, 1)).await.unwrap()[0];
    assert_eq!(made.state, "made");
    assert_eq!(
        made.track.as_deref(),
        Some(track_id("translated:en").as_str())
    );
    assert_eq!((made.lines_done, made.lines_total), (Some(2), Some(2)));
    // Settled: followed once more from before it settled, not after.
    assert_eq!(followed(&pool, alice, &everyone, 0).await.unwrap().len(), 1);
    let later = crate::db::unix_now() + 1;
    assert!(
        followed(&pool, alice, &everyone, later)
            .await
            .unwrap()
            .is_empty()
    );

    // The file changed: its old translation and who asked for it go.
    sqlx::query("UPDATE media_files SET size = 6 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        followed(&pool, alice, &everyone, 0)
            .await
            .unwrap()
            .is_empty()
    );
    super::super::forget_outdated(&pool, dir.path())
        .await
        .unwrap();
    let asks: i64 = sqlx::query_scalar("SELECT count(*) FROM machine_translation_asks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(asks, 0);
}

#[tokio::test]
async fn a_failure_says_why_and_asking_again_starts_afresh() {
    let (pool, alice, _) = library().await;
    let dir = tempfile::tempdir().unwrap();
    ask(&pool, dir.path(), &asked("en", BROKEN)).await.unwrap();
    follow(&pool, alice, (1, 5, 1), "en").await.unwrap();
    translate(&pool, dir.path()).await;
    let failed = &of_file(&pool, (1, 5, 1)).await.unwrap()[0];
    assert_eq!(failed.state, "failed");
    assert!(
        failed
            .error
            .as_deref()
            .unwrap()
            .contains("the model failed")
    );
    assert_eq!(failed.track, None);
    assert_eq!(failed.lines_total, Some(1));

    ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap();
    let again = &of_file(&pool, (1, 5, 1)).await.unwrap()[0];
    assert_eq!(
        (again.state.as_str(), &again.error, again.lines_total),
        ("waiting", &None, None)
    );
    let everyone = Access::everything();
    assert_eq!(
        followed(&pool, alice, &everyone, i64::MAX)
            .await
            .unwrap()
            .len(),
        1
    );
    // A person who goes takes their asks with them, not the translation.
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(of_file(&pool, (1, 5, 1)).await.unwrap().len(), 1);
}
