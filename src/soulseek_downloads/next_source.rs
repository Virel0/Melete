//! The next source, when a Soulseek download of a wanted album or song fails once slskd has it:
//! a file the peer refused, timed out, errored or was cancelled, or a batch slskd lost. The
//! next best accepted Soulseek result of the same search, as [`artist_search::best_first`]
//! ranks them for grabbing, is grabbed from a user none of the album's or song's downloads has
//! failed with, until the search has had [`TRIES`] downloads, the first one included. Nothing
//! is grabbed when the album or song is on disk or on its way meanwhile, or isn't wanted or
//! monitored any more. The failed download says what became of the next source, unless its
//! result was the search's only accepted Soulseek one, and the next source's download says why
//! it's from there while it downloads.

use std::collections::HashSet;

use super::*;
use crate::{album_search, artist_search, book_search, song_search};

/// Soulseek downloads a search gets at most for its album or song, the first one included:
/// most failures are one user's (a refusal, a ban, a file changed since the search), so trying
/// a few more costs little.
pub(crate) const TRIES: i64 = 5;

/// What a failed transfer's state says happened, as the next source's note puts it.
pub(super) fn cause(state: &str) -> &'static str {
    if state.contains("Rejected") {
        "a Soulseek user refused the file"
    } else if state.contains("TimedOut") {
        "a Soulseek user's transfer timed out"
    } else if state.contains("Cancelled") {
        "a Soulseek user's transfer was cancelled"
    } else {
        "a Soulseek user's transfer failed"
    }
}

/// What happened when slskd no longer knows a download's batch.
pub(super) const LOST: &str = "slskd lost track of the last one";

/// What a download is for: one of these.
#[derive(Default, sqlx::FromRow)]
pub(crate) struct For {
    #[sqlx(rename = "wanted_album_id")]
    pub(crate) album: Option<i64>,
    #[sqlx(rename = "wanted_song_id")]
    pub(crate) song: Option<i64>,
    #[sqlx(rename = "wanted_book_id")]
    pub(crate) book: Option<i64>,
    #[sqlx(rename = "wanted_comic_id")]
    pub(crate) comic: Option<i64>,
}

/// A download's search, and what it's for.
#[derive(sqlx::FromRow)]
struct Failed {
    search_id: Option<i64>,
    username: String,
    #[sqlx(flatten)]
    whose: For,
}

async fn load(pool: &SqlitePool, id: i64) -> sqlx::Result<Failed> {
    sqlx::query_as(
        "SELECT search_id, json_extract(soulseek, '$.username') AS username, wanted_album_id,
             wanted_song_id, wanted_book_id, wanted_comic_id
         FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
}

/// What's been used up: the search's Soulseek downloads, and the users the album or song has
/// failed with.
struct Used {
    tries: i64,
    users: HashSet<String>,
}

/// Grabs the next source after download `id` failed for `cause`, and adds what became of it to
/// the failed download's message. Trouble is said there and logged, not passed up, so the other
/// downloads are still followed.
pub(super) async fn after_failure(pool: &SqlitePool, slskd: &slskd::Client, id: i64, cause: &str) {
    let said = match next(pool, slskd, id, cause).await {
        Ok(None) => return,
        Ok(Some(said)) => said,
        Err(err) => {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't grab the next Soulseek source"
            );
            format!("couldn't try the next source: {err:#}")
        }
    };
    let added = sqlx::query(
        "UPDATE downloads SET message = coalesce(message || '; ', '') || ? WHERE id = ?",
    )
    .bind(said)
    .bind(id)
    .execute(pool)
    .await;
    if let Err(err) = added {
        tracing::warn!(
            error = format!("{err:#}"),
            "couldn't say what became of the next Soulseek source"
        );
    }
}

/// Grabs the next source for failed download `id`; what to add to its message, or None when
/// nothing was looked for.
async fn next(
    pool: &SqlitePool,
    slskd: &slskd::Client,
    id: i64,
    cause: &str,
) -> anyhow::Result<Option<String>> {
    let failed = load(pool, id).await?;
    let Some(search_id) = failed.search_id else {
        return Ok(None);
    };
    if !needed(pool, &failed.whose).await? {
        return Ok(None);
    }
    let soulseek: Vec<(i64, String)> = artist_search::best_first(pool, search_id)
        .await?
        .into_iter()
        .filter_map(|(release_id, _, user)| Some((release_id, user?)))
        .collect();
    let mut used = used_up(pool, &failed.whose, search_id).await?;
    // The search's one Soulseek result failed: there was never another to try.
    if used.tries <= 1 && soulseek.len() <= 1 {
        return Ok(None);
    }
    if let Err(err) = slskd.ensure_signed_in().await {
        return Ok(Some(format!("no other source was tried: {err:#}")));
    }
    for (release_id, user) in soulseek {
        if used.tries >= TRIES {
            break;
        }
        if used.users.contains(&user) {
            continue;
        }
        match grab(pool, slskd, release_id).await? {
            Ok(download) => {
                let n = used.tries + 1;
                let note = format!("trying the next source ({n} of {TRIES}) after {cause}");
                sqlx::query(
                    "UPDATE downloads SET next_source_note = ?1,
                         message = ?1 || ': ' || coalesce(message, '')
                     WHERE id = ?2",
                )
                .bind(note)
                .bind(download.id)
                .execute(pool)
                .await?;
                return Ok(Some(format!(
                    "the next source is being tried ({n} of {TRIES})"
                )));
            }
            // A queue slskd refused is a failed download of its own, and counts as a try.
            Err(refused) => {
                tracing::info!(
                    release_id,
                    why = refused.to_string(),
                    "couldn't grab a next Soulseek source"
                );
                used = used_up(pool, &failed.whose, search_id).await?;
            }
        }
    }
    Ok(Some(if used.tries >= TRIES {
        format!("all {TRIES} tries are used, so it stays failed")
    } else {
        "no other accepted result from another Soulseek user is left, so it stays failed".into()
    }))
}

/// Whether download `id`, still under way, has another source to make way for: its search has a
/// try left and an accepted result from a user who hasn't failed it.
pub(super) async fn another(pool: &SqlitePool, id: i64) -> anyhow::Result<bool> {
    let own = load(pool, id).await?;
    let Some(search_id) = own.search_id else {
        return Ok(false);
    };
    let failed = failed_users(pool, &own.whose).await?;
    let sources = artist_search::best_first(pool, search_id).await?;
    let left = sources
        .into_iter()
        .filter_map(|(_, _, user)| user)
        .any(|user| user != own.username && !failed.contains(&user));
    Ok(left && tries(pool, search_id).await? < TRIES)
}

/// Whether the album, song, book or comic still wants a download: wanted, monitored (an album and its
/// artist), and neither on disk nor on its way.
async fn needed(pool: &SqlitePool, whose: &For) -> anyhow::Result<bool> {
    match (whose.album, whose.song) {
        (Some(album), _) => {
            let monitored: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM wanted_albums w
                                JOIN wanted_artists a ON a.id = w.wanted_artist_id
                                WHERE w.id = ? AND w.monitored = 1 AND a.monitored = 1)",
            )
            .bind(album)
            .fetch_one(pool)
            .await?;
            Ok(monitored && !album_search::taken(pool, album).await?)
        }
        (None, Some(song)) => Ok(!song_search::taken(pool, song).await?),
        (None, None) => {
            let target = match (whose.book, whose.comic) {
                (Some(book), _) => book_search::Target::Book(book),
                (None, Some(comic)) => book_search::Target::Comic(comic),
                (None, None) => return Ok(false),
            };
            Ok(!book_search::taken(pool, target).await?)
        }
    }
}

/// What the search and its album or song have used up so far.
async fn used_up(pool: &SqlitePool, whose: &For, search_id: i64) -> sqlx::Result<Used> {
    Ok(Used {
        tries: tries(pool, search_id).await?,
        users: failed_users(pool, whose).await?,
    })
}

/// How many Soulseek downloads the search has had.
async fn tries(pool: &SqlitePool, search_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM downloads WHERE source = 'soulseek' AND search_id = ?")
        .bind(search_id)
        .fetch_one(pool)
        .await
}

/// The Soulseek users a download of the same thing has failed with, from any search.
pub(crate) async fn failed_users(pool: &SqlitePool, whose: &For) -> sqlx::Result<HashSet<String>> {
    let users: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT json_extract(soulseek, '$.username') FROM downloads
         WHERE source = 'soulseek' AND state = 'failed'
           AND (wanted_album_id = ? OR wanted_song_id = ? OR wanted_book_id = ?
                OR wanted_comic_id = ?)",
    )
    .bind(whose.album)
    .bind(whose.song)
    .bind(whose.book)
    .bind(whose.comic)
    .fetch_all(pool)
    .await?;
    Ok(users.into_iter().collect())
}

#[cfg(test)]
mod tests;
