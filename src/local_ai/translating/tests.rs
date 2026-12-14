use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// "Translates" a line by writing it in capitals, and fails on one that says "broken".
struct Shouting;

impl Translates for Shouting {
    fn line(&self, text: &str) -> anyhow::Result<String> {
        anyhow::ensure!(!text.contains("broken"), "the model failed on purpose");
        Ok(text.to_uppercase())
    }
}

const FRENCH: &str = "WEBVTT\r\n\r\nNOTE fetched\r\n\r\n1\r\n00:00:01.000 --> 00:00:02.500 line:90%\r\n<i>Bonjour</i>\r\nle monde\r\n\r\n00:00:03.000 --> 00:00:04.000\r\nÇa &amp; là &lt;3\r\n\r\n00:00:05.000 --> 00:00:06.000\r\n<c.yellow></c>\r\n";

#[test]
fn reads_a_webvtt_files_lines_without_their_tags() {
    assert_eq!(
        lines_of(FRENCH),
        [
            Line {
                timing: "00:00:01.000 --> 00:00:02.500 line:90%".into(),
                text: "Bonjour le monde".into(),
            },
            Line {
                timing: "00:00:03.000 --> 00:00:04.000".into(),
                text: "Ça & là <3".into(),
            },
        ]
    );
    let written = webvtt(&lines_of(FRENCH), "fr", "translation-fr-en-1");
    assert!(written.starts_with("WEBVTT\n\nNOTE Translated from fr by translation-fr-en-1"));
    assert!(
        written.ends_with("00:00:03.000 --> 00:00:04.000\nÇa &amp; là &lt;3\n\n"),
        "{written}"
    );
    assert_eq!(lines_of(&written), lines_of(FRENCH), "read back as written");
}

#[test]
fn finds_the_model_for_a_pair_of_languages() {
    assert_eq!(
        translator("fr", "en").map(|m| m.id),
        Some("translation-fr-en-1")
    );
    assert_eq!(translator("en", "de"), None);
    assert_eq!(translator("en", "en"), None);
    assert_eq!(into_from("en"), ["fr"]);
    assert_eq!(into_from("ja"), ["en", "fr"]);
    assert!(into_from("ko").is_empty());
    for model in TRANSLATORS {
        assert_eq!(model.files.len(), 4, "{}", model.id);
        assert!(model.files[0].name.ends_with(".bpk"));
        assert!(model.files[1].name.ends_with("-source.spm"));
        assert!(model.files[2].name.ends_with("-vocab.json"));
    }
}

/// A library with file 1 (size 5, time 1), the local AI and translation on.
async fn library() -> SqlitePool {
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
    pool
}

fn asked<'a>(into: &'a str, vtt: &'a str) -> Ask<'a> {
    Ask {
        version: (1, 5, 1),
        track: "o1a2b3c4d",
        from: "fr",
        into,
        vtt,
    }
}

#[tokio::test]
async fn translates_what_was_asked_for_once_and_keeps_it_for_the_files_version() {
    let pool = library().await;
    let dir = tempfile::tempdir().unwrap();
    let loads = Arc::new(AtomicUsize::new(0));
    let counted = loads.clone();
    let load = move |model: Model, _threads| {
        assert_eq!(model.id, "translation-fr-en-1");
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Shouting)
    };

    // Nothing asked: the model isn't even loaded.
    assert_eq!(
        translate_all(&pool, dir.path(), load.clone(), || false)
            .await
            .unwrap(),
        0
    );
    assert_eq!(loads.load(Ordering::SeqCst), 0);

    assert_eq!(
        ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap(),
        Standing::Waiting
    );
    assert_eq!(
        ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap(),
        Standing::Waiting,
        "asked twice, kept once"
    );
    assert!(made_for(&pool, (1, 5, 1)).await.unwrap().is_empty());

    assert_eq!(
        translate_all(&pool, dir.path(), load.clone(), || false)
            .await
            .unwrap(),
        1
    );
    assert_eq!(loads.load(Ordering::SeqCst), 1);
    let kept = std::fs::read_to_string(path(dir.path(), (1, 5, 1), "en")).unwrap();
    assert_eq!(
        lines_of(&kept),
        [
            Line {
                timing: "00:00:01.000 --> 00:00:02.500 line:90%".into(),
                text: "BONJOUR LE MONDE".into(),
            },
            Line {
                timing: "00:00:03.000 --> 00:00:04.000".into(),
                text: "ÇA & LÀ <3".into(),
            },
        ]
    );
    assert!(kept.contains("NOTE Translated from fr by translation-fr-en-1"));
    assert!(!source_path(dir.path(), (1, 5, 1), "en").exists());
    assert_eq!(
        made_for(&pool, (1, 5, 1)).await.unwrap(),
        [("en".to_owned(), "fr".to_owned())]
    );
    assert_eq!(
        ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap(),
        Standing::Made
    );
    assert_eq!(
        translate_all(&pool, dir.path(), load.clone(), || false)
            .await
            .unwrap(),
        0,
        "made once"
    );

    // The file changes: what was made for it goes.
    sqlx::query("UPDATE media_files SET size = 6")
        .execute(&pool)
        .await
        .unwrap();
    translate_all(&pool, dir.path(), load, || false)
        .await
        .unwrap();
    assert!(!path(dir.path(), (1, 5, 1), "en").exists());
    assert!(made_for(&pool, (1, 5, 1)).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_failure_is_said_when_asked_again_and_tried_again() {
    let pool = library().await;
    let dir = tempfile::tempdir().unwrap();
    let broken = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nbroken\n";
    ask(&pool, dir.path(), &asked("en", broken)).await.unwrap();
    assert_eq!(
        translate_all(&pool, dir.path(), |_, _| Ok(Shouting), || false)
            .await
            .unwrap(),
        0
    );
    assert!(!path(dir.path(), (1, 5, 1), "en").exists());
    let Standing::Failed(why) = ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap() else {
        panic!("the failure isn't said");
    };
    assert!(why.contains("failed on purpose"), "{why}");
    assert_eq!(
        translate_all(&pool, dir.path(), |_, _| Ok(Shouting), || false)
            .await
            .unwrap(),
        1,
        "tried again, with the subtitle asked for then"
    );

    // A model that can't be loaded fails what was waiting for it, with why.
    ask(&pool, dir.path(), &asked("fr", FRENCH))
        .await
        .unwrap_err();
    sqlx::query(
        "INSERT INTO machine_translations (file_id, size, modified_at, language, source_track,
             source_language, model, state, cues, error, asked_at, made_at)
         VALUES (1, 5, 1, 'ja', 's2', 'en', 'translation-en-ja-1', 'waiting', 0, NULL, 0, NULL)",
    )
    .execute(&pool)
    .await
    .unwrap();
    translate_all(&pool, dir.path(), |_, _| Ok(Shouting), || false)
        .await
        .unwrap();
    let (error,): (String,) =
        sqlx::query_as("SELECT error FROM machine_translations WHERE language = 'ja'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(error.contains("no model translation-en-ja-1"), "{error}");
}

#[tokio::test]
async fn nothing_is_translated_while_translation_or_the_local_ai_is_off() {
    for setting in ["MELETE_LOCAL_AI_TRANSLATION", "MELETE_LOCAL_AI"] {
        let pool = library().await;
        let dir = tempfile::tempdir().unwrap();
        ask(&pool, dir.path(), &asked("en", FRENCH)).await.unwrap();
        sqlx::query("UPDATE settings SET value = 'off' WHERE name = ?")
            .bind(setting)
            .execute(&pool)
            .await
            .unwrap();
        assert!(!on(&pool).await.unwrap());
        let load = |_: Model, _| -> anyhow::Result<Shouting> { panic!("loaded while off") };
        assert_eq!(
            translate_all(&pool, dir.path(), load, || false)
                .await
                .unwrap(),
            0,
            "{setting}"
        );
        let (state,): (String,) = sqlx::query_as("SELECT state FROM machine_translations")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(state, "waiting", "left for when it's on again");
    }
}
