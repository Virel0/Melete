//! An admin's choice for a book or comic download held because its files didn't fit what's
//! wanted: "Import anyway" brings it home unchecked; "Wrong book" blocklists it, fails it and
//! searches for the book or comic again, grabbing the best result when downloads are on. A
//! comic's volumes it had placed already go to the library's trash, each only while it's still
//! the file placed ([`crate::upgrades::set_aside_placed`]).

use super::*;
use crate::book_search::Target;

/// The held download `id`'s wanted book or comic, or why there's nothing to choose.
async fn held_book(pool: &SqlitePool, id: i64) -> Result<Option<Target>, ApiError> {
    let row: Option<(Option<String>, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT held, wanted_book_id, wanted_comic_id FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    match row {
        None => Err(ApiError::new(StatusCode::NOT_FOUND, "no such download")),
        Some((None, ..)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "it isn't held: there's nothing to choose",
        )),
        Some((Some(_), book, comic)) => Ok(book.map(Target::Book).or(comic.map(Target::Comic))),
    }
}

async fn shown(pool: &SqlitePool, id: i64) -> Result<Json<Download>, ApiError> {
    let download = downloads::get(pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("download {id} vanished"))?;
    Ok(Json(download))
}

pub(super) async fn import_anyway(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<Download>, ApiError> {
    held_book(&state.pool, id).await?;
    sqlx::query(
        "UPDATE downloads SET held = NULL, import_anyway = 1, attempts = 0, next_attempt_at = NULL,
             message = 'an admin said to import it anyway; it comes home unchecked', updated_at = ?
         WHERE id = ? AND held IS NOT NULL",
    )
    .bind(crate::db::unix_now())
    .bind(id)
    .execute(&state.pool)
    .await?;
    shown(&state.pool, id).await
}

pub(super) async fn wrong_book(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<Download>, ApiError> {
    let book = held_book(&state.pool, id).await?;
    crate::blocklist::add(&state.pool, crate::blocklist::From::Download(id)).await?;
    let mut message = "an admin said it's the wrong book; the release is blocklisted".to_owned();
    // A comic's volumes that fitted were placed already: those still as placed go to the trash.
    if matches!(book, Some(Target::Comic(_))) {
        let set_aside = crate::upgrades::set_aside_placed(&state.pool, id).await?;
        message.push_str(&volumes_said(&set_aside));
    }
    sqlx::query(
        "UPDATE downloads SET held = NULL, state = 'failed', message = ?, updated_at = ?
         WHERE id = ? AND held IS NOT NULL",
    )
    .bind(message)
    .bind(crate::db::unix_now())
    .bind(id)
    .execute(&state.pool)
    .await?;
    if let Some(book) = book {
        let pool = state.pool.clone();
        let sources = crate::artist_search::Sources {
            slskd: state.slskd.clone(),
            pipeline: state.pipeline.clone(),
        };
        tokio::spawn(async move {
            if let Err(err) = search_again(&pool, &sources, book).await {
                tracing::warn!(error = format!("{err:#}"), ?book, "could not search again");
            }
        });
    }
    shown(&state.pool, id).await
}

/// What became of the volumes a comic download had placed, as its message goes on.
fn volumes_said(set_aside: &crate::upgrades::VolumesSetAside) -> String {
    let mut said = String::new();
    match set_aside.trashed.len() {
        0 => {}
        1 => said.push_str("; the volume it placed is in the library's trash"),
        n => said.push_str(&format!(
            "; the {n} volumes it placed are in the library's trash"
        )),
    }
    if !set_aside.left.is_empty() {
        said.push_str("; left in place: ");
        said.push_str(&set_aside.left.join("; "));
    }
    said
}

/// Searches for the wanted book or comic again, on Soulseek too for a book when slskd is set
/// up, and grabs the best result.
async fn search_again(
    pool: &SqlitePool,
    sources: &crate::artist_search::Sources,
    target: Target,
) -> anyhow::Result<()> {
    let client = crate::torznab::Client::new()?;
    let slskd = sources.slskd.as_deref();
    if let Ok(search_id) = crate::book_search::search(pool, &client, slskd, target).await? {
        crate::book_search::grab_best(pool, sources, search_id, &mut Vec::new()).await?;
    }
    Ok(())
}
