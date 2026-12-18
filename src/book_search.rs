//! Searching indexers for a wanted book, audiobook or comic: every turned-on indexer's
//! categories for its kind at once (ebooks 7000 and 7020, comics 7030, audiobooks 3030), each
//! result decided on with the book release rules (see [`crate::book_release`]). Every result is
//! kept with its reasons, as other searches' are, and the best accepted one can be grabbed: in
//! the colour wanted first, then the most wanted volumes, then the best format, then the most
//! seeders.

use sqlx::SqlitePool;

use crate::book_release::{self, Decision, Wanted};
use crate::db::unix_now;
use crate::downloads::{self, Pipeline, Refused as GrabRefused};
use crate::rss::Grabbed;
use crate::search::{IndexerOutcome, IndexerRow, Refused, enabled_indexers};
use crate::torznab;

/// Searches are kept this long, as other searches are.
const KEEP_SECONDS: i64 = 30 * 24 * 3600;

/// How many of the best results are tried before giving up, as for albums.
const GRAB_TRIES: usize = 3;

/// What a book search is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A wanted book or audiobook, by its row id.
    Book(i64),
    /// A wanted comic series, by its row id.
    Comic(i64),
}

impl Target {
    /// The column of `searches` and `downloads` that names it (code, never input).
    fn column(self) -> &'static str {
        match self {
            Target::Book(_) => "wanted_book_id",
            Target::Comic(_) => "wanted_comic_id",
        }
    }

    fn id(self) -> i64 {
        match self {
            Target::Book(id) | Target::Comic(id) => id,
        }
    }
}

/// The Torznab categories a kind is searched in: an indexer is asked in those of them it has.
pub fn categories(kind: &str) -> &'static [i64] {
    match kind {
        "book" => &[7000, 7020],
        "audiobook" => &[3030],
        _ => &[7030],
    }
}

/// The query for one indexer: a plain search in its categories for the kind.
fn params(indexer: &IndexerRow, wanted: &Wanted) -> Result<Vec<(&'static str, String)>, String> {
    let wanted_categories = categories(&wanted.kind);
    let found: Vec<String> = indexer
        .categories
        .iter()
        .filter(|c| wanted_categories.contains(c))
        .map(i64::to_string)
        .collect();
    if found.is_empty() {
        let what = match wanted.kind.as_str() {
            "book" => "ebook",
            "audiobook" => "audiobook",
            _ => "comics",
        };
        return Err(format!("it has no {what} categories"));
    }
    Ok(vec![
        ("cat", found.join(",")),
        ("t", "search".into()),
        ("q", query(wanted)),
    ])
}

/// What an indexer is asked: a book's author and title, or a comic's series without its colour
/// words, as a coloured edition's releases word its colour their own way.
pub fn query(wanted: &Wanted) -> String {
    match &wanted.author {
        Some(author) => format!("{author} {}", wanted.title),
        None => crate::books::colour::without_colour_words(&wanted.title),
    }
}

/// Whether a download for it is under way or waiting to come home.
pub async fn taken(pool: &SqlitePool, target: Target) -> sqlx::Result<bool> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM downloads WHERE {} = ?
             AND state IN ('downloading', 'completed', 'transferring'))",
        target.column()
    )))
    .bind(target.id())
    .fetch_one(pool)
    .await
}

/// Searches every turned-on indexer for a wanted book or comic and stores what they found,
/// decided on; returns the search's id.
pub async fn search(
    pool: &SqlitePool,
    client: &torznab::Client,
    target: Target,
) -> anyhow::Result<Result<i64, Refused>> {
    let wanted = match target {
        Target::Book(id) => book_release::wanted_book(pool, id).await?,
        Target::Comic(id) => book_release::wanted_comic(pool, id).await?,
    };
    let Some(wanted) = wanted else {
        return Ok(Err(Refused::NotWanted));
    };
    let indexers = enabled_indexers(pool).await?;
    if indexers.is_empty() {
        return Ok(Err(Refused::NoIndexers));
    }
    let rules = book_release::rules(pool).await?;
    let outcomes = ask_indexers(client, &indexers, &wanted).await?;
    let summary: Vec<&IndexerOutcome> = outcomes.iter().map(|(o, _)| o).collect();
    let decided: Vec<(i64, &torznab::Item, Decision)> = outcomes
        .iter()
        .flat_map(|(outcome, items)| {
            items.iter().map(|item| {
                let decision = book_release::decide(&item.title, &wanted, &rules);
                (outcome.indexer_id, item, decision)
            })
        })
        .collect();
    Ok(Ok(store(pool, target, &summary, &decided).await?))
}

/// Every indexer's answer, in the indexers' order.
async fn ask_indexers(
    client: &torznab::Client,
    indexers: &[IndexerRow],
    wanted: &Wanted,
) -> anyhow::Result<Vec<(IndexerOutcome, Vec<torznab::Item>)>> {
    let mut tasks = tokio::task::JoinSet::new();
    for (position, indexer) in indexers.iter().enumerate() {
        let params = params(indexer, wanted);
        let client = client.through(indexer.proxy);
        let (url, api_key, kind) = (indexer.url.clone(), indexer.api_key.clone(), indexer.kind);
        tasks.spawn(async move {
            let params = match params {
                Ok(params) => params,
                Err(why) => return (position, Err(why)),
            };
            let pairs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let endpoint = torznab::Endpoint {
                url: &url,
                api_key: &api_key,
            };
            let result = client.search_as(kind, &endpoint, &pairs).await;
            (position, result.map_err(|err| err.to_string()))
        });
    }
    let mut outcomes: Vec<Option<(IndexerOutcome, Vec<torznab::Item>)>> =
        indexers.iter().map(|_| None).collect();
    while let Some(joined) = tasks.join_next().await {
        let (position, result) = joined?;
        let indexer = &indexers[position];
        let (error, items) = match result {
            Ok(items) => (None, items),
            Err(error) => (Some(error), Vec::new()),
        };
        let outcome = IndexerOutcome {
            indexer_id: indexer.id,
            name: indexer.name.clone(),
            results: items.len(),
            error,
        };
        outcomes[position] = Some((outcome, items));
    }
    Ok(outcomes.into_iter().flatten().collect())
}

/// Keeps a search with every result and its decision; returns its id.
pub async fn store(
    pool: &SqlitePool,
    target: Target,
    summary: &[&IndexerOutcome],
    decided: &[(i64, &torznab::Item, Decision)],
) -> anyhow::Result<i64> {
    let now = unix_now();
    let mut tx = crate::db::write(pool).await?;
    sqlx::query("DELETE FROM searches WHERE searched_at < ?")
        .bind(now - KEEP_SECONDS)
        .execute(&mut *tx)
        .await?;
    let search_id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "INSERT INTO searches ({}, searched_at, indexers) VALUES (?, ?, ?) RETURNING id",
        target.column()
    )))
    .bind(target.id())
    .bind(now)
    .bind(serde_json::to_string(&summary)?)
    .fetch_one(&mut *tx)
    .await?;
    let sealing = crate::secrets::sealing(&mut *tx).await?;
    let link =
        |what, link: &Option<String>| crate::secrets::link_to_store(sealing, what, link.as_deref());
    for (indexer_id, item, decision) in decided {
        sqlx::query(
            "INSERT INTO release_decisions (search_id, indexer_id, title, size, seeders, peers,
                 published, infohash, download_url, guid, accepted, decision)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(search_id)
        .bind(indexer_id)
        .bind(&item.title)
        .bind(item.size.and_then(|s| i64::try_from(s).ok()))
        .bind(item.seeders)
        .bind(item.peers)
        .bind(item.published)
        .bind(&item.infohash)
        .bind(link(crate::secrets::DOWNLOAD_URL, &item.download_url)?)
        .bind(link(crate::secrets::GUID, &item.guid)?)
        .bind(decision.accepted)
        .bind(serde_json::to_string(&decision)?)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(search_id)
}

/// A search's accepted torrents, best first, leaving out blocklisted names.
pub async fn best_first(pool: &SqlitePool, search_id: i64) -> anyhow::Result<Vec<(i64, String)>> {
    let rows: Vec<(i64, String, String, Option<i64>)> = sqlx::query_as(
        "SELECT id, title, decision, seeders FROM release_decisions
         WHERE search_id = ? AND accepted = 1 AND soulseek IS NULL
           AND lower(title) NOT IN (SELECT lower(title) FROM blocklist)
         ORDER BY id",
    )
    .bind(search_id)
    .fetch_all(pool)
    .await?;
    let mut ranked = Vec::with_capacity(rows.len());
    for (id, title, decision, seeders) in rows {
        let decision: serde_json::Value = serde_json::from_str(&decision)?;
        let score = (
            !decision["fallback"].as_bool().unwrap_or(true),
            decision["volumes"].as_array().map_or(0, Vec::len),
            decision["rank"].as_i64().unwrap_or(-1),
            seeders.unwrap_or(0),
        );
        ranked.push((score, id, title));
    }
    // Best first; equals keep the order they were found in.
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(ranked
        .into_iter()
        .map(|(_, id, title)| (id, title))
        .collect())
}

/// Grabs the best accepted result of a search, trying the next when one can't be fetched.
pub async fn grab_best(
    pool: &SqlitePool,
    pipeline: Option<&Pipeline>,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<()> {
    for (release_id, title) in best_first(pool, search_id)
        .await?
        .into_iter()
        .take(GRAB_TRIES)
    {
        let Some(pipeline) = pipeline else {
            grabbed.push(Grabbed {
                release_id,
                title,
                upgrade: false,
                download_id: None,
                refused: Some("downloads are off (MELETE_DOWNLOADS)".into()),
            });
            return Ok(());
        };
        let outcome =
            downloads::grab(pool, &pipeline.deluge, &pipeline.fetcher, release_id).await?;
        let (download_id, refused, try_next) = match outcome {
            Ok(download) => (Some(download.id), None, false),
            Err(
                refused @ (GrabRefused::Fetch(_)
                | GrabRefused::Deluge(_)
                | GrabRefused::NoLink
                | GrabRefused::Blocklisted),
            ) => (None, Some(refused.to_string()), true),
            Err(refused) => (None, Some(refused.to_string()), false),
        };
        grabbed.push(Grabbed {
            release_id,
            title,
            upgrade: false,
            download_id,
            refused,
        });
        if !try_next {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
