//! How a wanted book, audiobook or comic series is getting on. A book is one thing and ends in
//! the library; a series is volumes, so it's in the library once every volume wanted is, and
//! until then says which are here. While one is looked for, its message says how the last search
//! went, as nothing else tells whoever asked that a search was made at all. Names of indexers
//! stay out of it: it's shown to people who aren't admins.

use super::*;
use crate::book_search::{self, Target};
use crate::search::IndexerOutcome;

/// How the wanted book or comic `target` is getting on; None when it isn't wanted.
pub async fn of_book(pool: &SqlitePool, target: Target) -> anyhow::Result<Option<Progress>> {
    let (table, column) = match target {
        Target::Book(_) => ("wanted_books", "wanted_book_id"),
        Target::Comic(_) => ("wanted_comics", "wanted_comic_id"),
    };
    let kind = match target {
        Target::Book(_) => "kind",
        Target::Comic(_) => "'comic'",
    };
    let wanted: Option<(String, bool, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {kind}, monitored = 1, added_at FROM {table} WHERE id = ?"
    )))
    .bind(target.id())
    .fetch_optional(pool)
    .await?;
    let Some((kind, looked_for, added_at)) = wanted else {
        return Ok(None);
    };
    let kind = match kind.as_str() {
        "book" => "book",
        "audiobook" => "audiobook",
        _ => "comic",
    };
    let title = book_search::name(pool, target).await?;
    let on_disk = book_search::on_disk(pool, target).await?;
    // One under way comes first, whenever it was grabbed; else the newest.
    let latest: Option<DownloadRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{DOWNLOAD_COLUMNS} WHERE d.{column} = ?
         ORDER BY d.state IN ('downloading', 'completed', 'transferring') DESC, d.id DESC LIMIT 1"
    )))
    .bind(target.id())
    .fetch_optional(pool)
    .await?;
    let named = |progress: Progress| Progress {
        kind,
        wanted_id: Some(target.id()),
        title: title.clone(),
        ..progress
    };
    let still = |step, message: Option<String>, last: Option<&DownloadRow>| Progress {
        kind,
        wanted_id: Some(target.id()),
        title: title.clone(),
        step,
        percent: None,
        message,
        download_id: last.map(|d| d.id),
        source: last.map(|d| d.source.clone()),
        updated_at: None,
        copied: None,
        dead: last.is_some_and(|d| d.dead),
    };
    let state = latest.as_ref().map_or("", |d| d.state.as_str());
    if ["downloading", "completed", "transferring"].contains(&state) && !on_disk {
        return Ok(latest.map(|d| named(from_download(d))));
    }
    // On disk; or a book just imported, that the scan hasn't seen yet. A series' import may be
    // some of its volumes only, so it goes by what's on disk.
    if on_disk || (state == "imported" && matches!(target, Target::Book(_))) {
        return Ok(Some(still(Step::InLibrary, None, latest.as_ref())));
    }
    let failed = latest.as_ref().filter(|d| d.state == "failed");
    let why = failed.map(|d| {
        let said = d.message.as_deref().unwrap_or("it didn't say why");
        format!("the last try failed: {said}")
    });
    let message = if !looked_for {
        why.clone().unwrap_or_else(|| "not monitored".into())
    } else {
        let mut said = match why {
            Some(why) => why,
            None => last_search(pool, target, (kind, added_at)).await?,
        };
        if let Target::Comic(id) = target
            && let Some(here) = volumes_here(pool, id).await?
        {
            said = format!("{here}; {said}");
        }
        said
    };
    let step = match (looked_for, failed) {
        (true, _) => Step::Searching,
        (false, Some(_)) => Step::Failed,
        (false, None) => Step::Wanted,
    };
    Ok(Some(still(step, Some(message), failed)))
}

/// How many of a series' volumes are here: "3 volumes are here"; None for none.
async fn volumes_here(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<String>> {
    let have = crate::book_release::comic_with_count(pool, id)
        .await?
        .map_or(0, |(wanted, _)| wanted.have.len());
    Ok(match have {
        0 => None,
        1 => Some("1 volume is here".into()),
        n => Some(format!("{n} volumes are here")),
    })
}

/// How the last search made for `target` went, in plain words: whether it found anything, and
/// why nothing came of it.
async fn last_search(
    pool: &SqlitePool,
    target: Target,
    (kind, added_at): (&str, i64),
) -> anyhow::Result<String> {
    type Row = (String, Option<String>, i64, i64);
    let search: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT s.indexers, s.soulseek,
             (SELECT count(*) FROM release_decisions r WHERE r.search_id = s.id),
             (SELECT count(*) FROM release_decisions r WHERE r.search_id = s.id AND r.accepted = 1)
         FROM searches s WHERE s.{} = ? AND s.rss_sync_id IS NULL
         ORDER BY s.id DESC LIMIT 1",
        match target {
            Target::Book(_) => "wanted_book_id",
            Target::Comic(_) => "wanted_comic_id",
        }
    )))
    .bind(target.id())
    .fetch_optional(pool)
    .await?;
    let Some((indexers, soulseek, found, accepted)) = search else {
        return not_searched(pool, added_at).await;
    };
    let indexers: Vec<IndexerOutcome> = serde_json::from_str(&indexers)?;
    let soulseek: Option<crate::soulseek::Outcome> =
        soulseek.map(|s| serde_json::from_str(&s)).transpose()?;
    let soulseek_answered = soulseek.is_some_and(|s| s.error.is_none());
    if !soulseek_answered && indexers.iter().all(|i| i.error.is_some()) {
        let without = |i: &IndexerOutcome| {
            i.error
                .as_deref()
                .is_some_and(book_search::has_no_categories)
        };
        return Ok(if indexers.iter().all(without) {
            let what = book_search::category_name(kind);
            format!("no indexer that's set up has {what} categories, so it can't be found")
        } else {
            "the last search got no answer from any indexer; it's looked for again".into()
        });
    }
    let results = if found == 1 { "result" } else { "results" };
    Ok(match (found, accepted) {
        (0, _) => "searched, and nothing was found; looking out for a release".into(),
        (_, 0) => format!(
            "searched, and none of the {found} {results} fit what was asked; looking out for another"
        ),
        _ => {
            "a release that fits was found, but couldn't be fetched; looking out for another".into()
        }
    })
}

/// For how long after a title is wanted its first search is taken to be under way: it starts at
/// once, and is kept only when every indexer has answered.
const FIRST_SEARCH: i64 = 10 * 60;

/// Why a title wanted since `added_at` has no search yet.
async fn not_searched(pool: &SqlitePool, added_at: i64) -> anyhow::Result<String> {
    let indexers: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM indexers WHERE enabled = 1)")
            .fetch_one(pool)
            .await?;
    let downloads = crate::settings::value(pool, "MELETE_DOWNLOADS").await?;
    Ok(if !indexers {
        "not searched for yet: no indexer is set up".into()
    } else if downloads.as_deref() != Some("on") {
        "not searched for yet: downloads are turned off".into()
    } else if (0..FIRST_SEARCH).contains(&(unix_now() - added_at)) {
        "searching for it now".into()
    } else {
        "waiting for its first search".into()
    })
}

#[cfg(test)]
mod tests;
