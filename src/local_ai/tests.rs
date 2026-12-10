use std::path::Path;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use super::catalogue::{File, Model};
use super::files::{State, check, model_state, read_checked};
use super::vectors::{Progress, progress};
use super::*;

/// A catalogue entry for files written by a test, named as given, with each one's bytes.
fn model_of(files: &[(&str, &[u8])]) -> Model {
    let files: Vec<File> = files
        .iter()
        .map(|(name, bytes)| File {
            name: Box::leak(name.to_string().into_boxed_str()),
            what: "A test file",
            sha256: Box::leak(hex(bytes).into_boxed_str()),
            bytes: bytes.len() as u64,
        })
        .collect();
    Model {
        id: "test-model-1",
        task: "Tests",
        tier: 1,
        licence: "Apache-2.0",
        attribution: "Its authors",
        files: Box::leak(files.into_boxed_slice()),
    }
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Writes `bytes` to `path`, its time set to `at` seconds, so a check made before it can't
/// mistake it for the file it replaced.
fn write_at(path: &Path, bytes: &[u8], at: u64) {
    std::fs::write(path, bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
        .unwrap();
}

#[test]
fn threads_default_to_half_the_cores_and_stay_within_them() {
    assert_eq!(threads_from(None, 8), 4);
    assert_eq!(threads_from(None, 1), 1);
    assert_eq!(threads_from(Some("3"), 8), 3);
    assert_eq!(threads_from(Some(" 2 "), 8), 2);
    assert_eq!(threads_from(Some("64"), 8), 8);
    assert_eq!(threads_from(Some("0"), 8), 4);
    assert_eq!(threads_from(Some("lots"), 8), 4);
    assert_eq!(threads_from(Some(""), 0), 1);
}

#[test]
fn a_file_is_ready_only_with_the_catalogues_size_and_checksum() {
    let dir = tempfile::tempdir().unwrap();
    let model = model_of(&[("weights.bin", b"hello"), ("licence.txt", b"MIT")]);
    let weights = model.files[0];
    let states = |m: &Model| {
        check(dir.path(), m)
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
    };

    assert_eq!(states(&model), [State::Missing, State::Missing]);
    assert_eq!(model_state(&check(dir.path(), &model)), State::Missing);

    write_at(&dir.path().join("weights.bin"), b"hello", 1);
    assert_eq!(states(&model), [State::Ready, State::Missing]);
    assert_eq!(model_state(&check(dir.path(), &model)), State::Missing);
    assert_eq!(read_checked(dir.path(), &weights).unwrap(), b"hello");

    write_at(&dir.path().join("licence.txt"), b"MIT", 1);
    assert_eq!(model_state(&check(dir.path(), &model)), State::Ready);

    // The same size, other bytes: found again once the file changes.
    write_at(&dir.path().join("weights.bin"), b"jello", 2);
    assert_eq!(states(&model), [State::WrongChecksum, State::Ready]);
    assert_eq!(
        read_checked(dir.path(), &weights),
        Err(State::WrongChecksum)
    );
    assert_eq!(
        model_state(&check(dir.path(), &model)),
        State::WrongChecksum
    );

    write_at(&dir.path().join("weights.bin"), b"hi", 3);
    assert_eq!(states(&model), [State::WrongSize, State::Ready]);
    assert_eq!(read_checked(dir.path(), &weights), Err(State::WrongSize));

    // A folder where the file should be isn't it.
    std::fs::remove_file(dir.path().join("weights.bin")).unwrap();
    std::fs::create_dir(dir.path().join("weights.bin")).unwrap();
    assert_eq!(states(&model), [State::Missing, State::Ready]);
}

#[test]
fn the_catalogue_names_each_file_for_its_model_with_a_checksum() {
    for model in catalogue::MODELS {
        assert!(!model.files.is_empty(), "{} has no files", model.id);
        for file in model.files {
            assert!(
                file.name.starts_with(model.id),
                "{} isn't named for {}",
                file.name,
                model.id
            );
            assert_eq!(file.sha256.len(), 64);
            assert!(
                file.sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            assert!(file.bytes > 0);
        }
    }
}

/// A movies library and a shows library, with movies 1 and 2 matched to TMDB 10 and 20 (both
/// folders of 20, one gone), movie 3 not matched, and series 1 matched to TMDB 30.
async fn library() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/path/to/movies'),
             (2, 'shows', 'shows', '/path/to/shows');
         INSERT INTO tmdb_movies (tmdb_id, title, overview, genres, keywords, fetched_at) VALUES
             (10, 'Heist in Space', 'A crew robs a station.', '["Science Fiction"]', '["heist"]', 0),
             (20, 'A Dog''s Life', 'A sad film about a dog.', '["Drama"]', NULL, 0),
             (40, 'Not in the library', 'Trending.', '[]', NULL, 0);
         INSERT INTO tmdb_series (tmdb_id, name, overview, genres, fetched_at) VALUES
             (30, 'Harbour Town', 'Fishermen and their families.', '["Drama"]', 0);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation, match_tmdb_id, missing_since) VALUES
             (1, 1, 'Heist', 'Heist', 1, 10, NULL),
             (2, 1, 'Dog', 'Dog', 1, 20, NULL),
             (4, 1, 'Dog copy', 'Dog', 1, 20, 5),
             (3, 1, 'Unknown', 'Unknown', 1, NULL, NULL);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation, match_tmdb_id) VALUES
             (1, 2, 'Harbour', 'Harbour', 1, 30);"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

#[tokio::test]
async fn progress_counts_each_matched_title_once_and_the_current_models_vectors() {
    let pool = library().await;
    assert_eq!(
        progress(&pool).await.unwrap(),
        Progress {
            titles: 3,
            embedded: 0
        }
    );
    sqlx::query(
        "INSERT INTO tmdb_movie_vectors (tmdb_id, model, digest, vector, made_at) VALUES
             (10, ?1, zeroblob(32), x'0000803f', 0), (20, 'text-encoder-0', zeroblob(32), x'0000803f', 0),
             (40, ?1, zeroblob(32), x'0000803f', 0)",
    )
    .bind(catalogue::TEXT_ENCODER.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        progress(&pool).await.unwrap(),
        Progress {
            titles: 3,
            embedded: 1
        }
    );
}

#[cfg(feature = "local-ai")]
mod making {
    use helicon_models::{Pooling, Positions, TextEncoderConfig};

    use super::super::text::{LoadError, TextModel};
    use super::super::vectors::{due, embed_library, to_blob};
    use super::*;

    const TOKENIZER: &[u8] = include_bytes!("tiny-tokenizer.json");

    /// A tiny encoder with random weights, of the kind Granite is (XLM-RoBERTa positions, the
    /// first token's vector).
    fn tiny() -> TextEncoderConfig {
        TextEncoderConfig {
            vocab_size: 40,
            hidden_size: 16,
            layers: 2,
            heads: 4,
            intermediate_size: 32,
            max_positions: 24,
            type_vocab_size: 2,
            layer_norm_eps: 1e-12,
            padding_id: 1,
            positions: Positions::Roberta,
            pooling: Pooling::Cls,
            query_prefix: "",
            passage_prefix: "",
        }
    }

    /// A folder holding a tiny encoder's weights and tokenizer, and its catalogue entry.
    fn folder() -> (tempfile::TempDir, Model) {
        let dir = tempfile::tempdir().unwrap();
        let weights = dir.path().join("test-model-1.bpk");
        tiny()
            .init(&burn::tensor::Device::flex())
            .save(&weights)
            .unwrap();
        std::fs::write(dir.path().join("test-model-1-tokenizer.json"), TOKENIZER).unwrap();
        let weights = std::fs::read(&weights).unwrap();
        let model = model_of(&[
            ("test-model-1.bpk", &weights),
            ("test-model-1-tokenizer.json", TOKENIZER),
        ]);
        (dir, model)
    }

    async fn turn_on(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0)",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn vectors(pool: &SqlitePool) -> Vec<(String, i64, String, Vec<u8>)> {
        sqlx::query_as(
            "SELECT 'movie', tmdb_id, model, vector FROM tmdb_movie_vectors
             UNION ALL SELECT 'series', tmdb_id, model, vector FROM tmdb_series_vectors
             ORDER BY 1, 2",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn embed(pool: &SqlitePool, dir: &Path, model: &Model) -> usize {
        let (dir, entry) = (dir.to_path_buf(), *model);
        let load = move |threads| TextModel::load(&dir, &entry, &tiny(), threads);
        embed_library(pool, model, load, || false)
            .await
            .unwrap()
            .made
    }

    #[tokio::test]
    async fn every_matched_title_gets_a_unit_vector_once_and_again_when_its_text_changes() {
        let pool = library().await;
        let (dir, model) = folder();

        // Off: nothing is read.
        assert_eq!(embed(&pool, dir.path(), &model).await, 0);
        assert!(vectors(&pool).await.is_empty());

        turn_on(&pool).await;
        assert_eq!(embed(&pool, dir.path(), &model).await, 3);
        let made = vectors(&pool).await;
        let kept: Vec<(&str, i64)> = made.iter().map(|(k, id, _, _)| (k.as_str(), *id)).collect();
        assert_eq!(kept, [("movie", 10), ("movie", 20), ("series", 30)]);
        for (_, _, by, blob) in &made {
            assert_eq!(by, model.id);
            assert_eq!(blob.len(), 16 * 4);
            let length: f32 = blob
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!((length - 1.0).abs() < 1e-4, "length {length}");
        }

        // Nothing changed: nothing to do, and the model isn't even loaded.
        assert!(due(&pool, &model).await.unwrap().is_empty());
        let refused = move |_| Err::<TextModel, _>(LoadError::Model("not needed".to_owned()));
        assert_eq!(
            embed_library(&pool, &model, refused, || false)
                .await
                .unwrap()
                .made,
            0
        );

        // A new premise is read again; the other titles keep theirs.
        sqlx::query("UPDATE tmdb_movies SET overview = 'A crew robs a bank.' WHERE tmdb_id = 10")
            .execute(&pool)
            .await
            .unwrap();
        let again: Vec<i64> = due(&pool, &model)
            .await
            .unwrap()
            .iter()
            .map(|d| d.tmdb_id)
            .collect();
        assert_eq!(again, [10]);
        let digest = || async {
            sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT digest FROM tmdb_movie_vectors WHERE tmdb_id = 10",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let before = digest().await;
        // (The tiny encoder reads only a title's first words, so its vector may not change.)
        assert_eq!(embed(&pool, dir.path(), &model).await, 1);
        assert_ne!(digest().await, before);
        assert!(due(&pool, &model).await.unwrap().is_empty());
        assert_eq!(vectors(&pool).await[1..], made[1..]);
    }

    #[tokio::test]
    async fn a_new_model_reads_every_title_again() {
        let pool = library().await;
        turn_on(&pool).await;
        let (dir, model) = folder();
        assert_eq!(embed(&pool, dir.path(), &model).await, 3);
        let newer = Model {
            id: "test-model-2",
            ..model
        };
        assert_eq!(due(&pool, &newer).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_file_that_isnt_the_catalogues_is_never_loaded() {
        let pool = library().await;
        turn_on(&pool).await;
        let (dir, model) = folder();
        std::fs::write(dir.path().join("test-model-1-tokenizer.json"), b"{}").unwrap();
        let (path, entry) = (dir.path().to_path_buf(), model);
        let load = move |threads| TextModel::load(&path, &entry, &tiny(), threads);
        let err = embed_library(&pool, &model, load, || false)
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("test-model-1-tokenizer.json is WrongSize"),
            "{err}"
        );
        assert!(vectors(&pool).await.is_empty());
    }

    #[test]
    fn vectors_are_kept_as_little_endian_floats() {
        assert_eq!(to_blob(&[1.0, -2.5]), [0, 0, 128, 63, 0, 0, 32, 192]);
    }
}
