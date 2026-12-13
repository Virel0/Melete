//! Search by sound: a description becomes a vector with the description encoder, and the
//! tracks whose sound lies nearest it answer. The encoder is held between searches and let go
//! after ten minutes without one, as search by description holds its own.

use std::path::Path;

use sqlx::SqlitePool;

use super::super::catalogue::{DESCRIPTION_ENCODER, Model, SOUND_ENCODER};
#[cfg(feature = "local-ai")]
use super::super::search::held;

/// Search by sound on this server, holding the description encoder between searches; it
/// outlasts the API being set up afresh. Nothing is loaded until a search.
pub struct SoundSearcher {
    /// The encoder a description is read with, whose files must be ready.
    description: Model,
    /// The sound encoder whose vectors it's compared with.
    sound: Model,
    #[cfg(feature = "local-ai")]
    held: held::Slot<super::model::DescriptionModel>,
}

impl Default for SoundSearcher {
    /// Melete's encoders.
    fn default() -> Self {
        Self {
            description: DESCRIPTION_ENCODER,
            sound: SOUND_ENCODER,
            #[cfg(feature = "local-ai")]
            held: std::sync::Arc::default(),
        }
    }
}

impl SoundSearcher {
    /// A searcher with other encoders than Melete's, for tests.
    #[cfg(all(test, feature = "local-ai"))]
    pub fn with(description: Model, sound: Model) -> Self {
        Self {
            description,
            sound,
            held: std::sync::Arc::default(),
        }
    }

    /// Whether search by sound answers here, the models being in `folder`: in a build with the
    /// local AI, it and search by sound turned on, and the description encoder's files ready.
    ///
    /// # Errors
    ///
    /// When the settings can't be read.
    pub async fn answers(&self, pool: &SqlitePool, folder: &Path) -> sqlx::Result<bool> {
        Ok(super::super::BUILT
            && super::on(pool).await?
            && super::super::search::ready(folder, self.description).await)
    }

    /// The ids of the `limit` tracks present that `access` may see whose sound lies nearest
    /// `phrase`, nearest first; tracks not read yet aren't among them. The encoder is loaded
    /// from `folder` if it isn't held.
    ///
    /// # Errors
    ///
    /// When the encoder can't be loaded or run, or the vectors can't be read; always in a
    /// build without the local AI.
    pub async fn nearest(
        &self,
        pool: &SqlitePool,
        folder: &Path,
        access: &crate::access::Access,
        phrase: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<i64>> {
        #[cfg(feature = "local-ai")]
        {
            let wanted = self.describe(pool, folder, phrase).await?;
            let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT v.track_id, v.vector FROM music_track_sound_vectors v
                   JOIN music_tracks t ON t.id = v.track_id
                  WHERE t.missing_since IS NULL AND v.size = t.size
                    AND v.modified_at = t.modified_at AND v.model = ?
                    AND v.vector IS NOT NULL AND {}",
                access.track_sql("t")
            )))
            .bind(self.sound.id)
            .fetch_all(pool)
            .await?;
            let mut near: Vec<(f32, i64)> = rows
                .into_iter()
                .filter_map(|(id, blob)| {
                    let vector = super::super::vectors::from_blob(&blob)?;
                    Some((super::super::search::dot(&wanted, &vector)?, id))
                })
                .collect();
            near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            Ok(near.into_iter().take(limit).map(|(_, id)| id).collect())
        }
        #[cfg(not(feature = "local-ai"))]
        {
            let _ = (
                pool,
                folder,
                access,
                phrase,
                limit,
                self.description,
                self.sound,
            );
            anyhow::bail!("this build has no local AI")
        }
    }

    /// The vector of `phrase` from the description encoder, held, else loaded from `folder`;
    /// how long it took is noted for the admin page.
    ///
    /// # Errors
    ///
    /// When the encoder can't be loaded or run.
    #[cfg(feature = "local-ai")]
    pub async fn describe(
        &self,
        pool: &SqlitePool,
        folder: &Path,
        phrase: &str,
    ) -> anyhow::Result<Vec<f32>> {
        use super::super::timings::{Task, note};
        let (dir, model) = (folder.to_path_buf(), self.description);
        let encoder = held::model(&self.held, pool, move |threads| {
            Ok(super::model::DescriptionModel::load(&dir, &model, threads)?)
        })
        .await?;
        let phrase = phrase.to_owned();
        let started = std::time::Instant::now();
        let wanted = tokio::task::spawn_blocking(move || encoder.embed(&phrase)).await??;
        let took = started.elapsed();
        note(pool, self.description.id, Task::Search, 1, took).await?;
        Ok(wanted)
    }

    /// Whether the encoder is loaded now, for tests.
    #[cfg(all(test, feature = "local-ai"))]
    pub async fn holds(&self) -> bool {
        self.held.lock().await.is_some()
    }
}
