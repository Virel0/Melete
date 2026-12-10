//! The library's title vectors as picks read them: read from the database once and kept in
//! memory until one changes (`title_vectors_version`), so a home page asking for a dozen rows of
//! titles like one reads them once. Each title's crowding is worked out here too.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use helicon_models::taste::crowding;
use sqlx::SqlitePool;

use super::super::catalogue::TEXT_ENCODER;
use super::super::vectors::from_blob;

/// How many of the library's titles each title's crowding is measured against, picked evenly
/// from a larger library.
const SAMPLE: usize = 2000;

/// A title's vector, and its crowding once it's been worked out.
pub struct Entry {
    pub vector: Vec<f32>,
    crowding: Option<f32>,
}

/// Every title's vector from the text encoder, by kind (series or not) and TMDB id.
pub struct Library {
    titles: HashMap<(bool, i64), Entry>,
    /// The mean of the crowding known, standing in for a title's own until it's worked out.
    usual: f32,
}

impl Library {
    /// The vector of a series' or a movie's TMDB entry, when it has one.
    pub fn get(&self, series: bool, tmdb_id: i64) -> Option<&Entry> {
        self.titles.get(&(series, tmdb_id))
    }

    /// How crowded the library is around `entry`: its own crowding, or the library's mean
    /// while that isn't known.
    pub fn crowding(&self, entry: &Entry) -> f32 {
        entry.crowding.unwrap_or(self.usual)
    }
}

/// Which database, and which version of its vectors, a library was read from.
type Version = (Vec<u8>, i64);

/// The library last read.
static KEPT: Mutex<Option<(Version, Arc<Library>)>> = Mutex::new(None);

/// The library's vectors as they stand: the copy in memory while none has changed since it
/// was read, else read afresh.
///
/// # Errors
///
/// When the database can't be read.
pub async fn library(pool: &SqlitePool) -> sqlx::Result<Arc<Library>> {
    let version: Version =
        sqlx::query_as("SELECT token, version FROM title_vectors_version WHERE id = 1")
            .fetch_one(pool)
            .await?;
    let kept = KEPT.lock().ok().and_then(|kept| kept.clone());
    if let Some((at, library)) = kept
        && at == version
    {
        return Ok(library);
    }
    let rows: Vec<(bool, i64, Vec<u8>, Option<f64>)> = sqlx::query_as(
        "SELECT 0, tmdb_id, vector, crowding FROM tmdb_movie_vectors WHERE model = ?1
         UNION ALL
         SELECT 1, tmdb_id, vector, crowding FROM tmdb_series_vectors WHERE model = ?1",
    )
    .bind(TEXT_ENCODER.id)
    .fetch_all(pool)
    .await?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "crowding is kept from an f32"
    )]
    let titles: HashMap<(bool, i64), Entry> = rows
        .into_iter()
        .filter_map(|(series, tmdb_id, blob, crowding)| {
            let vector = from_blob(&blob)?;
            let crowding = crowding.map(|c| c as f32);
            Some(((series, tmdb_id), Entry { vector, crowding }))
        })
        .collect();
    let known: Vec<f32> = titles.values().filter_map(|e| e.crowding).collect();
    #[allow(
        clippy::cast_precision_loss,
        reason = "a library holds far fewer than 2^24 titles"
    )]
    let usual = if known.is_empty() {
        1.0
    } else {
        known.iter().sum::<f32>() / known.len() as f32
    };
    let library = Arc::new(Library { titles, usual });
    if let Ok(mut kept) = KEPT.lock() {
        *kept = Some((version, library.clone()));
    }
    Ok(library)
}

/// Works out every title's crowding when one's isn't known (a title's vector new or made
/// afresh), on at most `threads` cores. Returns how many it worked out.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn work_out_crowding(pool: &SqlitePool, threads: usize) -> anyhow::Result<usize> {
    let unknown: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM tmdb_movie_vectors WHERE model = ?1 AND crowding IS NULL)
             OR EXISTS (SELECT 1 FROM tmdb_series_vectors WHERE model = ?1 AND crowding IS NULL)",
    )
    .bind(TEXT_ENCODER.id)
    .fetch_one(pool)
    .await?;
    if !unknown {
        return Ok(0);
    }
    let library = library(pool).await?;
    let crowded = tokio::task::spawn_blocking(move || crowded(&library, threads)).await??;
    let mut tx = pool.begin().await?;
    for ((series, tmdb_id), crowding) in &crowded {
        let sql = if *series {
            "UPDATE tmdb_series_vectors SET crowding = ?1 WHERE tmdb_id = ?2 AND model = ?3"
        } else {
            "UPDATE tmdb_movie_vectors SET crowding = ?1 WHERE tmdb_id = ?2 AND model = ?3"
        };
        sqlx::query(sql)
            .bind(f64::from(*crowding))
            .bind(tmdb_id)
            .bind(TEXT_ENCODER.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(crowded.len())
}

/// Each title's crowding in `library`, measured against at most `SAMPLE` of its titles,
/// picked evenly, on `threads` cores.
fn crowded(library: &Library, threads: usize) -> anyhow::Result<Vec<((bool, i64), f32)>> {
    use rayon::prelude::*;
    let mut keys: Vec<(bool, i64)> = library.titles.keys().copied().collect();
    keys.sort_unstable();
    let every = keys.len().div_ceil(SAMPLE).max(1);
    let sample: Vec<&[f32]> = keys
        .iter()
        .step_by(every)
        .filter_map(|key| library.titles.get(key))
        .map(|e| e.vector.as_slice())
        .collect();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .thread_name(|i| format!("local-ai-{i}"))
        .build()?;
    Ok(pool.install(|| {
        keys.par_iter()
            .filter_map(|key| {
                let c = crowding(&library.titles.get(key)?.vector, &sample);
                Some((
                    *key,
                    if c.is_finite() && c > 0.0 {
                        c
                    } else {
                        f32::MIN_POSITIVE
                    },
                ))
            })
            .collect()
    }))
}
