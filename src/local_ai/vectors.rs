//! Each movie's and series' vector from the text encoder, made in the background: the TMDB
//! entries the library's folders are matched to, read as Helicon trained the encoder to read a
//! title (its name, genres, keywords and premise). A vector is kept with the model that made
//! it and the SHA-256 of the text it read, so a changed premise or a new model makes it again.
//! Titles not matched on TMDB have no text to read and get none.

use serde::Serialize;
use sqlx::SqlitePool;

use super::catalogue::TEXT_ENCODER;

/// How far the library's titles are embedded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Movies and series matched on TMDB, each TMDB entry once.
    pub titles: i64,
    /// Those with a vector from the current text encoder.
    pub embedded: i64,
}

/// How far the library's titles are embedded by the current text encoder.
///
/// # Errors
///
/// When the database can't be read.
pub async fn progress(pool: &SqlitePool) -> sqlx::Result<Progress> {
    let (titles, embedded): (i64, i64) = sqlx::query_as(
        "WITH matched (kind, tmdb_id) AS (
             SELECT DISTINCT 'movie', match_tmdb_id FROM movies
              WHERE match_tmdb_id IS NOT NULL AND missing_since IS NULL
             UNION ALL
             SELECT DISTINCT 'series', match_tmdb_id FROM series
              WHERE match_tmdb_id IS NOT NULL AND missing_since IS NULL
         )
         SELECT count(*),
                count(CASE WHEN m.kind = 'movie'
                    THEN (SELECT 1 FROM tmdb_movie_vectors v
                           WHERE v.tmdb_id = m.tmdb_id AND v.model = ?1)
                    ELSE (SELECT 1 FROM tmdb_series_vectors v
                           WHERE v.tmdb_id = m.tmdb_id AND v.model = ?1) END)
           FROM matched m",
    )
    .bind(TEXT_ENCODER.id)
    .fetch_one(pool)
    .await?;
    Ok(Progress { titles, embedded })
}

/// The little-endian bytes a vector is kept as.
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "vectors are made only by the local AI")
)]
pub fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A vector kept as [`to_blob`] made it; none when the bytes aren't whole floats.
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "vectors are read only by the local AI")
)]
pub fn from_blob(blob: &[u8]) -> Option<Vec<f32>> {
    let (floats, rest) = blob.as_chunks::<4>();
    (!floats.is_empty() && rest.is_empty())
        .then(|| floats.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

#[cfg(feature = "local-ai")]
pub use making::*;

#[cfg(feature = "local-ai")]
mod making {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use helicon_models::{TextEncoderConfig, title_text};
    use sha2::{Digest, Sha256};
    use sqlx::SqlitePool;

    use super::super::catalogue::{Model, TEXT_ENCODER};
    use super::super::text::TextModel;
    use super::super::timings::Task;
    use super::to_blob;
    use crate::transcode::Transcoder;

    /// How often the library is looked over for titles to embed, besides when asked.
    const EVERY: Duration = Duration::from_secs(30 * 60);
    /// How long after the server starts the first look waits.
    const HOLD: Duration = Duration::from_secs(3 * 60);
    /// How many titles are embedded and kept at a time, between checks for a transcode.
    const STEP: usize = 32;
    /// How long to wait while a video is transcoded before looking again.
    const WAIT: Duration = Duration::from_secs(30);

    /// What a run did.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Embedded {
        /// Titles given a vector.
        pub made: usize,
    }

    /// A title to embed: its kind (`movie` or `series`), TMDB id, text and the text's digest.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Due {
        pub kind: &'static str,
        pub tmdb_id: i64,
        pub text: String,
        pub digest: Vec<u8>,
    }

    /// Embeds the library's titles, with the local AI on, every half hour and when asked from
    /// Tasks, reading the models from `folder`; it waits while `transcoder` is busy.
    pub async fn run(pool: SqlitePool, folder: PathBuf, transcoder: Arc<Transcoder>) {
        crate::jobs::repeat_task_after(
            "title-vectors",
            HOLD,
            EVERY,
            &crate::jobs::TITLE_VECTORS,
            || async {
                let busy = || transcoder.busy();
                let folder = folder.clone();
                let load = move |threads| {
                    TextModel::load(
                        &folder,
                        &TEXT_ENCODER,
                        &TextEncoderConfig::granite_107m_multilingual(),
                        threads,
                    )
                };
                match embed_library(&pool, &TEXT_ENCODER, load, busy).await {
                    Ok(done) if done.made == 0 => {}
                    Ok(done) => {
                        tracing::info!(made = done.made, "embedded titles for local search")
                    }
                    Err(err) => tracing::warn!(
                        error = format!("{err:#}"),
                        "embedding titles for local search stopped"
                    ),
                }
                if let Err(err) = crowding(&pool).await {
                    tracing::warn!(
                        error = format!("{err:#}"),
                        "the library's crowding for picks couldn't be worked out"
                    );
                }
            },
        )
        .await;
    }

    /// With the local AI on, works out the crowding picks by taste need, when a title's
    /// isn't known.
    async fn crowding(pool: &SqlitePool) -> anyhow::Result<()> {
        if super::super::on(pool).await? {
            let threads = super::super::threads(pool).await?;
            super::super::taste::work_out_crowding(pool, threads).await?;
        }
        Ok(())
    }

    /// With the local AI on, gives every title [`due`] its vector from `model`, made by
    /// `load` (given the thread count) only when some are due, `STEP` at a time, waiting
    /// while `busy` says a video is transcoded.
    ///
    /// # Errors
    ///
    /// When the database can't be read or written, the model can't be made, or the
    /// encoder fails.
    pub async fn embed_library<L, B>(
        pool: &SqlitePool,
        model: &Model,
        load: L,
        busy: B,
    ) -> anyhow::Result<Embedded>
    where
        L: FnOnce(usize) -> Result<TextModel, super::super::text::LoadError> + Send + 'static,
        B: Fn() -> bool,
    {
        if !super::super::on(pool).await? {
            return Ok(Embedded::default());
        }
        let due = due(pool, model).await?;
        if due.is_empty() {
            return Ok(Embedded::default());
        }
        let threads = super::super::threads(pool).await?;
        let encoder = Arc::new(tokio::task::spawn_blocking(move || load(threads)).await??);
        let mut done = Embedded::default();
        for step in due.chunks(STEP) {
            while busy() {
                tokio::time::sleep(WAIT).await;
                if !super::super::on(pool).await? {
                    return Ok(done);
                }
            }
            let texts: Vec<String> = step.iter().map(|d| d.text.clone()).collect();
            let encoder = encoder.clone();
            let started = std::time::Instant::now();
            let vectors =
                tokio::task::spawn_blocking(move || encoder.embed_titles(&texts)).await??;
            let took = started.elapsed();
            super::super::timings::note(pool, model.id, Task::Title, step.len(), took).await?;
            for (title, vector) in step.iter().zip(vectors) {
                keep(pool, model, title, &vector).await?;
                done.made += 1;
            }
        }
        Ok(done)
    }

    /// The library's titles whose vector is missing, from another model, or of other text.
    ///
    /// # Errors
    ///
    /// When the database can't be read.
    pub async fn due(pool: &SqlitePool, model: &Model) -> sqlx::Result<Vec<Due>> {
        type Row = (
            String,
            i64,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<Vec<u8>>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT 'movie', t.tmdb_id, t.title, t.genres, t.keywords, t.overview, v.model, v.digest
               FROM tmdb_movies t LEFT JOIN tmdb_movie_vectors v ON v.tmdb_id = t.tmdb_id
              WHERE EXISTS (SELECT 1 FROM movies m WHERE m.match_tmdb_id = t.tmdb_id
                              AND m.missing_since IS NULL)
             UNION ALL
             SELECT 'series', t.tmdb_id, t.name, t.genres, t.keywords, t.overview, v.model, v.digest
               FROM tmdb_series t LEFT JOIN tmdb_series_vectors v ON v.tmdb_id = t.tmdb_id
              WHERE EXISTS (SELECT 1 FROM series s WHERE s.match_tmdb_id = t.tmdb_id
                              AND s.missing_since IS NULL)
             ORDER BY 1, 2",
        )
        .fetch_all(pool)
        .await?;
        let mut due = Vec::new();
        for (kind, tmdb_id, name, genres, keywords, overview, kept_model, kept_digest) in rows {
            let text = title_text(
                &name,
                &names(Some(&genres)),
                &names(keywords.as_deref()),
                overview.as_deref().unwrap_or_default(),
            );
            let digest = Sha256::digest(text.as_bytes()).to_vec();
            if kept_model.as_deref() == Some(model.id) && kept_digest.as_deref() == Some(&digest) {
                continue;
            }
            let kind = if kind == "movie" { "movie" } else { "series" };
            due.push(Due {
                kind,
                tmdb_id,
                text,
                digest,
            });
        }
        Ok(due)
    }

    /// The names in a JSON array of strings; none when it's missing or not one.
    fn names(json: Option<&str>) -> Vec<String> {
        json.and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or_default()
    }

    async fn keep(
        pool: &SqlitePool,
        model: &Model,
        title: &Due,
        vector: &[f32],
    ) -> sqlx::Result<()> {
        let sql = if title.kind == "movie" {
            "INSERT INTO tmdb_movie_vectors (tmdb_id, model, digest, vector, made_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (tmdb_id) DO UPDATE SET model = excluded.model,
                 digest = excluded.digest, vector = excluded.vector, made_at = excluded.made_at,
                 crowding = NULL"
        } else {
            "INSERT INTO tmdb_series_vectors (tmdb_id, model, digest, vector, made_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (tmdb_id) DO UPDATE SET model = excluded.model,
                 digest = excluded.digest, vector = excluded.vector, made_at = excluded.made_at,
                 crowding = NULL"
        };
        sqlx::query(sql)
            .bind(title.tmdb_id)
            .bind(model.id)
            .bind(&title.digest)
            .bind(to_blob(vector))
            .bind(crate::db::unix_now())
            .execute(pool)
            .await?;
        Ok(())
    }
}
