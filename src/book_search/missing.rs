//! Which wanted books, audiobooks and comics are missing, for "Search all missing" and RSS
//! syncs, and following a comic series' new volumes on MangaUpdates or by release names.

use super::*;
use crate::book_release::Chapters;
use crate::mangaupdates;

/// A monitored wanted book or comic, by target, with its name as shown.
pub type Missing = (Target, String);

/// MangaUpdates, when it's on (`MELETE_MANGAUPDATES`).
pub async fn mangaupdates_client(
    pool: &SqlitePool,
) -> sqlx::Result<Option<std::sync::Arc<mangaupdates::Client>>> {
    Ok(if crate::settings::mangaupdates(pool).await? {
        mangaupdates::shared()
    } else {
        None
    })
}

/// Reads again, once a week at most, the MangaUpdates page of each monitored wanted comic that
/// follows new volumes, so the volumes it lists come to be wanted, when `client` is given
/// (MangaUpdates is on); and keeps, for a comic whose count wasn't known when it was asked
/// for, the count its series has once it is.
pub async fn follow_new_volumes(
    pool: &SqlitePool,
    client: Option<&mangaupdates::Client>,
) -> anyhow::Result<()> {
    if let Some(client) = client {
        let followed: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT mu_series_id FROM wanted_comics
             WHERE monitored = 1 AND follow_new = 1 AND mu_series_id IS NOT NULL",
        )
        .fetch_all(pool)
        .await?;
        for series in followed {
            mangaupdates::refresh(pool, client, series, unix_now()).await?;
        }
    }
    sqlx::query(
        "UPDATE wanted_comics SET volumes_known =
             (SELECT volumes FROM mangaupdates_series m WHERE m.id = mu_series_id)
         WHERE volumes_known IS NULL AND mu_series_id IS NOT NULL",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Keeps the last volume of wanted comic series `id` that `names` (release names found for it)
/// show, when it's past the last one seen: how many volumes the series has while MangaUpdates
/// doesn't say. A comic that follows new volumes and wants only some, whose count wasn't known
/// when it was asked for, takes the first one seen as that count, so only volumes after it are
/// new. Returns whether that changed, so the volumes it wants can be read again. The last chapter
/// they show is kept beside it.
pub async fn see_volumes(
    pool: &SqlitePool,
    id: i64,
    wanted: &Wanted,
    names: &[&str],
) -> sqlx::Result<bool> {
    if let Some(last) = book_release::last_chapter_seen(names.iter().copied(), wanted) {
        sqlx::query(
            "UPDATE wanted_comics SET chapters_seen = ?1
             WHERE id = ?2 AND coalesce(chapters_seen, 0) < ?1",
        )
        .bind(last)
        .bind(id)
        .execute(pool)
        .await?;
    }
    let Some(last) = book_release::last_volume_seen(names.iter().copied(), wanted) else {
        return Ok(false);
    };
    let changed = sqlx::query(
        "UPDATE wanted_comics SET volumes_seen = ?1,
             volumes_known = CASE
                 WHEN volumes_known IS NULL AND wants = 'listed' AND follow_new = 1
                     AND (SELECT volumes FROM mangaupdates_series m WHERE m.id = mu_series_id)
                         IS NULL
                 THEN ?1 ELSE volumes_known END
         WHERE id = ?2 AND coalesce(volumes_seen, 0) < ?1",
    )
    .bind(last)
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

/// Every monitored wanted book, audiobook and comic still missing with nothing on its way, in
/// the order they were wanted: books first, then comics.
pub async fn missing(pool: &SqlitePool) -> anyhow::Result<Vec<Missing>> {
    let books: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM wanted_books WHERE monitored = 1 ORDER BY added_at, id")
            .fetch_all(pool)
            .await?;
    let comics: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM wanted_comics WHERE monitored = 1 ORDER BY added_at, id",
    )
    .fetch_all(pool)
    .await?;
    let targets = books
        .into_iter()
        .map(Target::Book)
        .chain(comics.into_iter().map(Target::Comic));
    let mut found = Vec::new();
    for target in targets {
        if still_missing(pool, target).await? {
            found.push((target, name(pool, target).await?));
        }
    }
    Ok(found)
}

/// How a wanted book or comic is named in notes: "Title by Author", "(audiobook)" after an
/// audiobook's.
pub async fn name(pool: &SqlitePool, target: Target) -> anyhow::Result<String> {
    Ok(match target {
        Target::Book(id) => {
            let (kind, title, author): (String, String, String) =
                sqlx::query_as("SELECT kind, title, author FROM wanted_books WHERE id = ?")
                    .bind(id)
                    .fetch_one(pool)
                    .await?;
            let audio = if kind == "audiobook" {
                " (audiobook)"
            } else {
                ""
            };
            format!("{title} by {author}{audio}")
        }
        Target::Comic(id) => {
            sqlx::query_scalar("SELECT title FROM wanted_comics WHERE id = ?")
                .bind(id)
                .fetch_one(pool)
                .await?
        }
    })
}

/// Whether a wanted book or comic is monitored and missing, or here and looked for in something
/// better, with nothing on its way (a held download is on its way until an admin chooses).
pub async fn still_missing(pool: &SqlitePool, target: Target) -> anyhow::Result<bool> {
    let table = match target {
        Target::Book(_) => "wanted_books",
        Target::Comic(_) => "wanted_comics",
    };
    let monitored: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ? AND monitored = 1)"
    )))
    .bind(target.id())
    .fetch_one(pool)
    .await?;
    Ok(monitored
        && !taken(pool, target).await?
        && (!on_disk(pool, target).await? || could_be_better(pool, target).await?))
}

/// Whether a wanted book or comic that's here is looked for in something better.
async fn could_be_better(pool: &SqlitePool, target: Target) -> anyhow::Result<bool> {
    let wanted = match target {
        Target::Book(id) => book_release::wanted_book(pool, id).await?,
        Target::Comic(id) => book_release::wanted_comic(pool, id).await?,
    };
    Ok(wanted.is_some_and(|w| w.better.wanted()))
}

/// Whether all that's wanted is in a library: a book in one of its kind, by its author and
/// title or an ISBN it's wanted by; every wanted volume of a comic, or, while how many volumes
/// its series has isn't known, any of them. One that isn't wanted any more counts as there.
pub async fn on_disk(pool: &SqlitePool, target: Target) -> anyhow::Result<bool> {
    Ok(match target {
        Target::Book(id) => {
            sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT 1 FROM wanted_books w WHERE w.id = ?
                 AND NOT EXISTS (SELECT 1 FROM book_works k
                     JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
                     JOIN libraries l ON l.id = e.library_id
                         AND l.kind = iif(w.kind = 'book', 'books', 'audiobooks')
                     WHERE k.key = w.key OR e.isbn IN
                         (SELECT isbn FROM wanted_book_isbns WHERE wanted_book_id = w.id)))",
            )
            .bind(id)
            .fetch_one(pool)
            .await?
        }
        Target::Comic(id) => book_release::comic_with_count(pool, id)
            .await?
            .is_none_or(|(wanted, count)| !comic_missing(&wanted, count)),
    })
}

/// Whether a comic has a wanted volume no comics library has (while how many volumes it has
/// isn't known, whether no library has any volume it wants), or a chapter wanted before its
/// volume.
pub fn comic_missing(wanted: &Wanted, count: Option<i64>) -> bool {
    if wanted.chapters.as_ref().is_some_and(Chapters::missing) {
        return true;
    }
    match book_release::missing_volumes(wanted, count) {
        Some(volumes) => !volumes.is_empty(),
        None => {
            let (from, listed) = match &wanted.wants {
                book_release::Wants::From(from, listed) => (*from, listed.as_slice()),
                _ => (0.0, &[][..]),
            };
            !wanted.have.iter().any(|v| *v >= from)
                || listed.iter().any(|v| !wanted.have.contains(v))
        }
    }
}

#[cfg(test)]
mod tests;
