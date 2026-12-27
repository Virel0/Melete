//! An admin's choice for a download held because of what's in it, or a book or comic whose files
//! didn't fit what's wanted: "Import anyway" brings it home without that check; "Wrong book"
//! ("Block it" for a film, a series or music) blocklists it, fails it and searches for what it
//! was for again, grabbing the best result when downloads are on. A comic's volumes it had
//! placed already go to the library's trash, each only while it's still the file placed
//! ([`crate::upgrades::set_aside_placed`]).

use super::*;
use crate::book_search::Target;
use crate::search::Target as Title;

/// What a held download was for.
#[derive(Debug, Clone, Copy)]
enum For {
    Book(Target),
    Title(Title),
    /// Music, or something that isn't wanted any more: nothing is searched for here.
    Other,
}

#[derive(sqlx::FromRow)]
struct Held {
    held: Option<String>,
    wanted_book_id: Option<i64>,
    wanted_comic_id: Option<i64>,
    wanted_movie_id: Option<i64>,
    wanted_series_id: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
}

/// What the held download `id` was for, or why there's nothing to choose.
async fn held_for(pool: &SqlitePool, id: i64) -> Result<For, ApiError> {
    let row: Option<Held> = sqlx::query_as(
        "SELECT held, wanted_book_id, wanted_comic_id, wanted_movie_id, wanted_series_id, season,
                episode
         FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such download"));
    };
    if row.held.is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "it isn't held: there's nothing to choose",
        ));
    }
    let Held { episode, .. } = row;
    Ok(if let Some(book) = row.wanted_book_id {
        For::Book(Target::Book(book))
    } else if let Some(comic) = row.wanted_comic_id {
        For::Book(Target::Comic(comic))
    } else if let Some(movie) = row.wanted_movie_id {
        For::Title(Title::Movie(movie))
    } else if let (Some(id), Some(season)) = (row.wanted_series_id, row.season) {
        For::Title(Title::Series {
            id,
            season,
            episode,
        })
    } else {
        For::Other
    })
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
    let message = match held_for(&state.pool, id).await? {
        For::Book(_) => "an admin said to import it anyway; it comes home unchecked",
        For::Title(_) | For::Other => "an admin said to import it anyway, whatever it holds",
    };
    sqlx::query(
        "UPDATE downloads SET held = NULL, import_anyway = 1, attempts = 0, next_attempt_at = NULL,
             message = ?, updated_at = ?
         WHERE id = ? AND held IS NOT NULL",
    )
    .bind(message)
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
    let was_for = held_for(&state.pool, id).await?;
    crate::blocklist::add(&state.pool, crate::blocklist::From::Download(id)).await?;
    let mut message = match was_for {
        For::Book(_) => "an admin said it's the wrong book; the release is blocklisted",
        For::Title(_) | For::Other => "an admin blocked it; the release is blocklisted",
    }
    .to_owned();
    // A comic's volumes that fitted were placed already: those still as placed go to the trash.
    if matches!(was_for, For::Book(Target::Comic(_))) {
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
    if let For::Title(title) = was_for {
        let pool = state.pool.clone();
        let sources = crate::fulfil::Sources {
            pipeline: state.pipeline.clone(),
            ..Default::default()
        };
        tokio::spawn(async move {
            if let Err(err) = title_again(&pool, &sources, id, title).await {
                tracing::warn!(error = format!("{err:#}"), ?title, "could not search again");
            }
        });
    }
    if let For::Book(book) = was_for {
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

/// Searches for the wanted movie or series again, as a download that proved to be another title
/// does, and says on download `id` what came of it.
async fn title_again(
    pool: &SqlitePool,
    sources: &crate::fulfil::Sources,
    id: i64,
    title: Title,
) -> anyhow::Result<()> {
    let note = crate::transfer::search_again(pool, sources, title).await?;
    sqlx::query("UPDATE downloads SET message = message || '; ' || ? WHERE id = ?")
        .bind(note)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Searches for the wanted book or comic again, on Soulseek too when slskd is set up, and grabs
/// the best result.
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
