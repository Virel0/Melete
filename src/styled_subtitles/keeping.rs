//! Where fetched styled subtitles are kept: in the data folder's `subtitles/styled/`, a folder
//! for each version of a file (`<file id>-<size>-<modified>`) holding `subtitles.ass` and its
//! fonts as `font<n>`, with a row in `styled_subtitles` saying where they came from and how
//! they were fitted. Never in the library. Only what was fitted to the file as it is now is
//! offered; an admin can remove it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// From `from` (in the script's own time) on, lines move by `offset` seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub from: f64,
    pub offset: f64,
}

/// A font kept with fetched subtitles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptFont {
    /// Its name as the release gave it, without folders or control characters.
    pub file_name: String,
    /// One of the types fonts are offered as, from its first bytes.
    pub mime_type: String,
    pub size: u64,
}

/// Styled subtitles kept for a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub file_id: i64,
    pub size: i64,
    pub modified_at: i64,
    pub language: String,
    /// The feed's host.
    pub source: String,
    /// The release they came from.
    pub release: String,
    /// "subtitles" or "speech".
    pub fitted_by: String,
    pub pieces: Vec<Piece>,
    pub lines: i64,
    pub matched: i64,
    pub fonts: Vec<KeptFont>,
    pub fetched_at: i64,
}

/// The folder kept for one version of a file.
pub fn folder(subtitles: &Path, file_id: i64, size: i64, modified_at: i64) -> PathBuf {
    subtitles
        .join("styled")
        .join(format!("{file_id}-{size}-{modified_at}"))
}

/// The script kept in `folder`.
pub fn script_path(folder: &Path) -> PathBuf {
    folder.join("subtitles.ass")
}

/// Font `n` (its place in [`Kept::fonts`]) kept in `folder`.
pub fn font_path(folder: &Path, n: usize) -> PathBuf {
    folder.join(format!("font{n}"))
}

/// The track id kept subtitles have in a file's subtitle list: `f` and 8 hex digits from their
/// language, so it stays put while other tracks come and go.
pub fn track_id(language: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("styled:{language}").as_bytes());
    let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("f{hex}")
}

type Row = (
    i64,
    i64,
    i64,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    String,
    i64,
);

const COLUMNS: &str = "file_id, size, modified_at, language, source, release, fitted_by, shifts, \
                       lines, matched, fonts, fetched_at";

fn from_row(row: Row) -> Kept {
    let (file_id, size, modified_at, language, source, release, fitted_by, shifts) =
        (row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7);
    Kept {
        file_id,
        size,
        modified_at,
        language,
        source,
        release,
        fitted_by,
        pieces: serde_json::from_str(&shifts).unwrap_or_default(),
        lines: row.8,
        matched: row.9,
        fonts: serde_json::from_str(&row.10).unwrap_or_default(),
        fetched_at: row.11,
    }
}

/// What's kept for file `file_id` as it is now (`size`, `modified_at`), with its folder, when
/// its script is still there.
///
/// # Errors
///
/// When the database can't be read.
pub async fn current(
    pool: &SqlitePool,
    subtitles: &Path,
    file_id: i64,
    size: i64,
    modified_at: i64,
) -> sqlx::Result<Option<(Kept, PathBuf)>> {
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM styled_subtitles WHERE file_id = ? AND size = ? AND modified_at = ?"
    )))
    .bind(file_id)
    .bind(size)
    .bind(modified_at)
    .fetch_optional(pool)
    .await?;
    let Some(kept) = row.map(from_row) else {
        return Ok(None);
    };
    let dir = folder(subtitles, file_id, size, modified_at);
    let there = tokio::fs::try_exists(script_path(&dir))
        .await
        .unwrap_or(false);
    Ok(there.then_some((kept, dir)))
}

/// What's kept for a series' episodes as they are now, by season and episode, each with its
/// season and episode.
///
/// # Errors
///
/// When the database can't be read.
pub async fn for_series(pool: &SqlitePool, series_id: i64) -> sqlx::Result<Vec<(i64, i64, Kept)>> {
    let files: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT f.id, f.season, f.episode FROM styled_subtitles k
         JOIN media_files f ON f.id = k.file_id AND f.size = k.size
              AND f.modified_at = k.modified_at AND f.missing_since IS NULL
         WHERE f.series_id = ? ORDER BY f.season, f.episode, f.id",
    )
    .bind(series_id)
    .fetch_all(pool)
    .await?;
    let mut found = Vec::new();
    for (file_id, season, episode) in files {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM styled_subtitles WHERE file_id = ?"
        )))
        .bind(file_id)
        .fetch_optional(pool)
        .await?;
        if let Some(row) = row {
            found.push((season, episode, from_row(row)));
        }
    }
    Ok(found)
}

/// Styled subtitles being saved: a folder of their own (`styled/.<n>.part`), fonts written to it
/// as they arrive, then the script, and only then moved into place, so a reader never sees half
/// of it. Removed if dropped before [`Saving::finish`].
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "saved by the fetching step, which comes next")
)]
pub struct Saving {
    partial: PathBuf,
    fonts: usize,
    done: bool,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "saved by the fetching step, which comes next")
)]
impl Saving {
    /// Starts saving in `subtitles`, clearing any save left half done (one fetch runs at a
    /// time, so none is under way).
    ///
    /// # Errors
    ///
    /// When the folder can't be written.
    pub async fn start(subtitles: &Path) -> anyhow::Result<Saving> {
        let styled = subtitles.join("styled");
        tokio::fs::create_dir_all(&styled).await?;
        let mut listing = tokio::fs::read_dir(&styled).await?;
        while let Some(entry) = listing.next_entry().await? {
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|n| n.starts_with('.') && n.ends_with(".part"))
            {
                tokio::fs::remove_dir_all(entry.path()).await?;
            }
        }
        let mut suffix = [0u8; 8];
        getrandom::fill(&mut suffix)
            .map_err(|e| anyhow::anyhow!("no randomness available: {e}"))?;
        let partial = styled.join(format!(".{}.part", u64::from_le_bytes(suffix)));
        tokio::fs::create_dir_all(&partial).await?;
        Ok(Saving {
            partial,
            fonts: 0,
            done: false,
        })
    }

    /// Writes the next font, as it arrives.
    ///
    /// # Errors
    ///
    /// When it can't be written.
    pub async fn font(&mut self, font: &[u8]) -> anyhow::Result<()> {
        tokio::fs::write(font_path(&self.partial, self.fonts), font).await?;
        self.fonts += 1;
        Ok(())
    }

    /// Keeps `script` (already fitted) with the fonts written for `kept`'s file version, in
    /// place of anything kept for that file before.
    ///
    /// # Errors
    ///
    /// When the folder or the database can't be written.
    pub async fn finish(
        mut self,
        pool: &SqlitePool,
        subtitles: &Path,
        kept: &Kept,
        script: &str,
    ) -> anyhow::Result<()> {
        tokio::fs::write(script_path(&self.partial), script).await?;
        remove_files(subtitles, kept.file_id).await?;
        let dir = folder(subtitles, kept.file_id, kept.size, kept.modified_at);
        tokio::fs::rename(&self.partial, &dir).await?;
        self.done = true;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT OR REPLACE INTO styled_subtitles ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )))
        .bind(kept.file_id)
        .bind(kept.size)
        .bind(kept.modified_at)
        .bind(&kept.language)
        .bind(&kept.source)
        .bind(&kept.release)
        .bind(&kept.fitted_by)
        .bind(serde_json::to_string(&kept.pieces)?)
        .bind(kept.lines)
        .bind(kept.matched)
        .bind(serde_json::to_string(&kept.fonts)?)
        .bind(kept.fetched_at)
        .execute(pool)
        .await?;
        Ok(())
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_dir_all(&self.partial);
        }
    }
}

/// Keeps `script` and `fonts` for `kept`'s file version at once (tests).
#[cfg(test)]
pub async fn keep(
    pool: &SqlitePool,
    subtitles: &Path,
    kept: &Kept,
    script: &str,
    fonts: &[Vec<u8>],
) -> anyhow::Result<()> {
    let mut saving = Saving::start(subtitles).await?;
    for font in fonts {
        saving.font(font).await?;
    }
    saving.finish(pool, subtitles, kept, script).await
}

/// Removes what's kept for file `file_id`, any version: its folders and its row. Whether there
/// was anything.
///
/// # Errors
///
/// When the database or the folder can't be written.
pub async fn remove(pool: &SqlitePool, subtitles: &Path, file_id: i64) -> anyhow::Result<bool> {
    let gone = sqlx::query("DELETE FROM styled_subtitles WHERE file_id = ?")
        .bind(file_id)
        .execute(pool)
        .await?
        .rows_affected();
    let removed = remove_files(subtitles, file_id).await?;
    Ok(gone > 0 || removed)
}

/// Removes every folder kept for file `file_id`; whether there was one.
async fn remove_files(subtitles: &Path, file_id: i64) -> anyhow::Result<bool> {
    let styled = subtitles.join("styled");
    let mut listing = match tokio::fs::read_dir(&styled).await {
        Ok(listing) => listing,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let prefix = format!("{file_id}-");
    let mut removed = false;
    while let Some(entry) = listing.next_entry().await? {
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| n.starts_with(&prefix)) {
            tokio::fs::remove_dir_all(entry.path()).await?;
            removed = true;
        }
    }
    Ok(removed)
}
