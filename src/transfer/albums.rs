//! Fixing an album's tracks once they're in place, before its download counts as imported.

use super::*;

/// Fixes the album's tracks just placed ([`album_fix`]), and only those, before the download
/// counts as imported.
pub(crate) async fn fix(
    pool: &SqlitePool,
    fixes: &Fixes,
    id: i64,
    album: i64,
    plan: &Plan,
) -> Result<String, Stop> {
    sqlx::query(
        "UPDATE downloads SET message = 'measuring and tagging', updated_at = ? WHERE id = ?",
    )
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await
    .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
    let tracks: Vec<PathBuf> = plan
        .files
        .iter()
        .filter(|f| has_extension(&f.name, AUDIO_EXTENSIONS))
        .map(|f| plan.dir.join(&f.folder).join(&f.name))
        .collect();
    let has_cover = plan.files.iter().any(|f| is_cover(&f.name));
    album_fix::fix(pool, fixes, id, album, &plan.dir, &tracks, has_cover)
        .await
        .map_err(Stop::Retry)
}
