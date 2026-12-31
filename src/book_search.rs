//! Searching indexers for a wanted book, audiobook or comic: every turned-on indexer's
//! categories for its kind at once (ebooks 7000 and 7020, comics 7030, audiobooks 3030), and
//! Soulseek too when slskd is set up ([`crate::book_soulseek`]), each
//! result decided on with the book release rules (see [`crate::book_release`]). Every result is
//! kept with its reasons, as other searches' are, and the best accepted one can be grabbed,
//! whichever source it's from: in the colour wanted first, then the most wanted volumes, then
//! the most wanted chapters, then
//! the best format, then the most seeders.

use sqlx::SqlitePool;

use crate::artist_search::Sources;
use crate::book_release::{self, Decision, Wanted};
use crate::book_soulseek::{self, Found};
use crate::db::unix_now;
use crate::downloads::{self, Refused as GrabRefused};
use crate::rss::Grabbed;
use crate::search::{IndexerOutcome, IndexerRow, Refused, enabled_indexers};
use crate::{slskd, soulseek, soulseek_downloads, torznab};

mod missing;
pub use missing::*;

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

    /// The wanted book's or comic's row id.
    pub fn id(self) -> i64 {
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

/// What [`categories`] are called: "ebook", "audiobook" or "comics".
pub fn category_name(kind: &str) -> &'static str {
    match kind {
        "book" => "ebook",
        "audiobook" => "audiobook",
        _ => "comics",
    }
}

/// Whether an indexer's `error` is only that it wasn't asked, having none of the categories.
pub fn has_no_categories(error: &str) -> bool {
    error.starts_with("it has no ") && error.ends_with(" categories")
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
        let what = category_name(&wanted.kind);
        return Err(format!("it has no {what} categories"));
    }
    let words = if indexer.kind == torznab::Kind::Nyaa && wanted.kind == "book" {
        // Its books are light novels, whose releases don't name the author.
        book_release::nyaa_query(&wanted.title)
    } else {
        query(wanted)
    };
    Ok(vec![
        ("cat", found.join(",")),
        ("t", "search".into()),
        ("q", words),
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

/// Searches every turned-on indexer, and Soulseek when `slskd` is given, for a wanted book or
/// comic and stores what they found, decided on; returns the search's id.
pub async fn search(
    pool: &SqlitePool,
    client: &torznab::Client,
    slskd: Option<&slskd::Client>,
    target: Target,
) -> anyhow::Result<Result<i64, Refused>> {
    search_skipping(pool, client, slskd, target, &[]).await
}

/// [`search`], leaving out the indexers in `skipped`, as a run for what's missing does once
/// they've reached their limit.
pub async fn search_skipping(
    pool: &SqlitePool,
    client: &torznab::Client,
    slskd: Option<&slskd::Client>,
    target: Target,
    skipped: &[i64],
) -> anyhow::Result<Result<i64, Refused>> {
    let wanted = match target {
        Target::Book(id) => book_release::wanted_book(pool, id).await?,
        Target::Comic(id) => book_release::wanted_comic(pool, id).await?,
    };
    let Some(wanted) = wanted else {
        return Ok(Err(Refused::NotWanted));
    };
    let mut indexers = enabled_indexers(pool).await?;
    indexers.retain(|i| !skipped.contains(&i.id));
    if indexers.is_empty() && slskd.is_none() {
        return Ok(Err(Refused::NoIndexers));
    }
    let rules = book_release::rules(pool).await?;
    // A book by its author and title; a comic by its series, without its colour words.
    let asking_soulseek = async {
        let client = slskd?;
        let (author, title) = match wanted.author.as_deref() {
            Some(author) => (author, wanted.title.clone()),
            None => ("", query(&wanted)),
        };
        Some(soulseek::search_loosely(client, author, &title).await)
    };
    let (outcomes, answered) =
        tokio::join!(ask_indexers(client, &indexers, &wanted), asking_soulseek);
    let outcomes = outcomes?;
    let wanted = match target {
        Target::Comic(id) => {
            let names: Vec<&str> = outcomes
                .iter()
                .flat_map(|(_, items)| items.iter().map(|i| i.title.as_str()))
                .collect();
            match see_volumes(pool, id, &wanted, &names).await? {
                true => book_release::wanted_comic(pool, id)
                    .await?
                    .unwrap_or(wanted),
                false => wanted,
            }
        }
        Target::Book(_) => wanted,
    };
    let soulseek = answered.map(|answer| book_soulseek::found(answer, &wanted, &rules));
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
    Ok(Ok(store(
        pool,
        target,
        &summary,
        &decided,
        soulseek.as_ref(),
    )
    .await?))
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
    soulseek: Option<&Found>,
) -> anyhow::Result<i64> {
    store_for(pool, (target, None), summary, decided, soulseek).await
}

/// [`store`], as a search of RSS sync `rss_sync_id` when one is given.
pub(crate) async fn store_for(
    pool: &SqlitePool,
    (target, rss_sync_id): (Target, Option<i64>),
    summary: &[&IndexerOutcome],
    decided: &[(i64, &torznab::Item, Decision)],
    soulseek: Option<&Found>,
) -> anyhow::Result<i64> {
    let now = unix_now();
    let mut tx = crate::db::write(pool).await?;
    sqlx::query("DELETE FROM searches WHERE searched_at < ?")
        .bind(now - KEEP_SECONDS)
        .execute(&mut *tx)
        .await?;
    let search_id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "INSERT INTO searches ({}, searched_at, indexers, soulseek, rss_sync_id)
         VALUES (?, ?, ?, ?, ?) RETURNING id",
        target.column()
    )))
    .bind(target.id())
    .bind(now)
    .bind(serde_json::to_string(&summary)?)
    .bind(
        soulseek
            .map(|f| serde_json::to_string(&f.outcome))
            .transpose()?,
    )
    .bind(rss_sync_id)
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
    for (candidate, name, decision) in soulseek.map(|f| f.results.as_slice()).unwrap_or_default() {
        sqlx::query(
            "INSERT INTO release_decisions (search_id, title, size, accepted, decision, soulseek)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(search_id)
        .bind(name)
        .bind(candidate.size())
        .bind(decision.accepted)
        .bind(serde_json::to_string(&decision)?)
        .bind(serde_json::to_string(&candidate.source)?)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(search_id)
}

/// A search's accepted results, best first, leaving out blocklisted names: each one's id,
/// title, and Soulseek user (none for a torrent).
pub async fn best_first(
    pool: &SqlitePool,
    search_id: i64,
) -> anyhow::Result<Vec<(i64, String, Option<String>)>> {
    /// A result's id, title, decision, seeders, and Soulseek user.
    type Row = (i64, String, String, Option<i64>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, title, decision, seeders, json_extract(soulseek, '$.username')
         FROM release_decisions
         WHERE search_id = ? AND accepted = 1
           AND lower(title) NOT IN (SELECT lower(title) FROM blocklist)
         ORDER BY id",
    )
    .bind(search_id)
    .fetch_all(pool)
    .await?;
    let mut ranked = Vec::with_capacity(rows.len());
    for (id, title, decision, seeders, user) in rows {
        let decision: serde_json::Value = serde_json::from_str(&decision)?;
        let holds = |chapter: bool| {
            decision["volumes"].as_array().map_or(0, |held| {
                let is = |v: &&serde_json::Value| {
                    v.as_str().is_some_and(|v| v.starts_with('c')) == chapter
                };
                held.iter().filter(is).count()
            })
        };
        let score = (
            !decision["fallback"].as_bool().unwrap_or(true),
            // Any volume before any number of chapters: chapters only fill in until one is out.
            holds(false),
            holds(true),
            decision["rank"].as_i64().unwrap_or(-1),
            seeders.unwrap_or(0),
        );
        ranked.push((score, id, title, user));
    }
    // Best first; equals keep the order they were found in.
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(ranked
        .into_iter()
        .map(|(_, id, title, user)| (id, title, user))
        .collect())
}

/// Grabs the best accepted result of a search, trying the next when one can't be fetched: a
/// torrent needs Deluge, a Soulseek result slskd.
pub async fn grab_best(
    pool: &SqlitePool,
    sources: &Sources,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<()> {
    let mut said_off = false;
    for (release_id, title, user) in best_first(pool, search_id)
        .await?
        .into_iter()
        .take(GRAB_TRIES)
    {
        let outcome = match (user.is_some(), &sources.slskd, &sources.pipeline) {
            (true, Some(slskd), _) => soulseek_downloads::grab(pool, slskd, release_id).await?,
            (true, None, _) => Err(GrabRefused::Soulseek),
            (false, _, Some(pipeline)) => {
                downloads::grab(pool, &pipeline.deluge, &pipeline.fetcher, release_id).await?
            }
            // Said once; a Soulseek result further down may still be fetched.
            (false, _, None) => {
                if !said_off {
                    grabbed.push(Grabbed {
                        release_id,
                        title,
                        upgrade: false,
                        download_id: None,
                        refused: Some("downloads are off (MELETE_DOWNLOADS)".into()),
                    });
                }
                said_off = true;
                continue;
            }
        };
        let (download_id, refused, try_next) = match outcome {
            Ok(download) => (Some(download.id), None, false),
            Err(
                refused @ (GrabRefused::Fetch(_)
                | GrabRefused::Deluge(_)
                | GrabRefused::NoLink
                | GrabRefused::FailedBefore(_)
                | GrabRefused::Blocklisted
                | GrabRefused::NotAccepted(_)
                | GrabRefused::Slskd(_)
                | GrabRefused::Soulseek),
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
