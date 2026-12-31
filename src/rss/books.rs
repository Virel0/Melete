//! Wanted books, audiobooks and comics looked out for in RSS syncs. When any are wanted, each
//! indexer is also asked, in a request of its own, for its newest releases in the categories of
//! the kinds wanted, and each new release listed in a kind's categories is checked against the
//! wanted books and comics of that kind by name, as a book search's results are; one that names
//! more than one is refused for all of them. With downloads on, the best accepted one is grabbed
//! for a book no library has, or a comic, with nothing on its way. Soulseek has no feed, so it
//! isn't asked.

use super::*;
use crate::book_release::{self, Decision};
use crate::book_search::{self, Target};

/// A wanted book or comic RSS releases are checked against.
pub(super) struct WantedBook {
    pub(super) target: Target,
    pub(super) wanted: book_release::Wanted,
}

/// What RSS releases are checked against: each monitored wanted book or audiobook still
/// missing with nothing on its way, and each monitored wanted comic with nothing on its way
/// (whether a release has a volume it lacks is decided release by release). A comic that
/// follows new volumes has its MangaUpdates page read first, once a week at most, when
/// MangaUpdates is on.
pub(super) async fn wanted_books(pool: &SqlitePool) -> anyhow::Result<Vec<WantedBook>> {
    let client = book_search::mangaupdates_client(pool).await?;
    book_search::follow_new_volumes(pool, client.as_deref()).await?;
    let books: Vec<i64> = sqlx::query_scalar("SELECT id FROM wanted_books WHERE monitored = 1")
        .fetch_all(pool)
        .await?;
    let comics: Vec<i64> = sqlx::query_scalar("SELECT id FROM wanted_comics WHERE monitored = 1")
        .fetch_all(pool)
        .await?;
    let mut found = Vec::new();
    for id in books {
        if book_search::still_missing(pool, Target::Book(id)).await?
            && let Some(wanted) = book_release::wanted_book(pool, id).await?
        {
            found.push(WantedBook {
                target: Target::Book(id),
                wanted,
            });
        }
    }
    for id in comics {
        if !book_search::taken(pool, Target::Comic(id)).await?
            && let Some(wanted) = book_release::wanted_comic(pool, id).await?
        {
            found.push(WantedBook {
                target: Target::Comic(id),
                wanted,
            });
        }
    }
    Ok(found)
}

/// The categories indexers are asked for: those of each kind wanted.
pub(super) fn book_categories(books: &[WantedBook]) -> Vec<i64> {
    let mut categories: Vec<i64> = books
        .iter()
        .flat_map(|b| book_search::categories(&b.wanted.kind).iter().copied())
        .collect();
    categories.sort_unstable();
    categories.dedup();
    categories
}

/// A release listed in book categories only (ebooks and comics, 7000 to 7999).
pub(super) fn is_book(item: &torznab::Item) -> bool {
    !item.categories.is_empty() && item.categories.iter().all(|c| (7000..8000).contains(c))
}

/// The kind of book a release is by the categories it's listed in: comics (7030), audiobooks
/// (3030) or ebooks (7000 to 7999 otherwise); None for anything else.
fn kind_of(item: &torznab::Item) -> Option<&'static str> {
    let listed = |c: i64| item.categories.contains(&c);
    if listed(7030) {
        Some("comic")
    } else if listed(3030) {
        Some("audiobook")
    } else if is_book(item) {
        Some("book")
    } else {
        None
    }
}

/// Which wanted book or comic each new release names, among those of its kind; one that names
/// several is refused for all of them.
pub(super) fn group_by_book<'a>(
    books: &[WantedBook],
    fresh: &Fresh<'a>,
) -> Vec<(usize, Found<'a>)> {
    let mut groups: Vec<(usize, Found)> = Vec::new();
    for &(indexer_id, item, _) in fresh {
        let Some(kind) = kind_of(item) else {
            continue;
        };
        let fitting: Vec<usize> = books
            .iter()
            .enumerate()
            .filter(|(_, b)| b.wanted.kind == kind && book_release::names(&item.title, &b.wanted))
            .map(|(n, _)| n)
            .collect();
        let why = (fitting.len() > 1)
            .then(|| format!("it could be any of {} wanted books", fitting.len()));
        for n in fitting {
            match groups.iter_mut().find(|(book, _)| *book == n) {
                Some((_, releases)) => releases.push((indexer_id, item, why.clone())),
                None => groups.push((n, vec![(indexer_id, item, why.clone())])),
            }
        }
    }
    groups
}

/// Decides on each wanted book's new releases with the book release rules, refusing those with
/// a reason found here, and keeps them as searches of the sync. Each kept search, with its
/// target.
pub(super) async fn decide_books(
    pool: &SqlitePool,
    books: &[WantedBook],
    groups: &[(usize, Found<'_>)],
    sync_id: i64,
    summary: &[&IndexerOutcome],
) -> anyhow::Result<Vec<(Target, i64)>> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let rules = book_release::rules(pool).await?;
    let mut stored = Vec::new();
    for (n, releases) in groups {
        let book = &books[*n];
        // A comic's releases first show how far its series has come out.
        let seen = match book.target {
            Target::Comic(id) => {
                let names: Vec<&str> = releases
                    .iter()
                    .map(|(_, item, _)| item.title.as_str())
                    .collect();
                book_search::see_volumes(pool, id, &book.wanted, &names).await?
            }
            Target::Book(_) => false,
        };
        let again = match (seen, book.target) {
            (true, Target::Comic(id)) => book_release::wanted_comic(pool, id).await?,
            _ => None,
        };
        let wanted = again.as_ref().unwrap_or(&book.wanted);
        let decided: Vec<(i64, &torznab::Item, Decision)> = releases
            .iter()
            .map(|(indexer_id, item, why)| {
                let mut decision = book_release::decide(&item.title, wanted, &rules);
                if let Some(why) = why {
                    decision.reasons.insert(0, why.clone());
                    decision.accepted = false;
                }
                (*indexer_id, *item, decision)
            })
            .collect();
        let search_id =
            book_search::store_for(pool, (book.target, Some(sync_id)), summary, &decided, None)
                .await?;
        stored.push((book.target, search_id));
    }
    Ok(stored)
}

/// Grabs the best accepted release of each kept search, trying the next when one can't be
/// fetched, for a book still missing or a comic, each with nothing on its way.
pub(super) async fn grab_books(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    stored: &[(Target, i64)],
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<()> {
    for &(target, search_id) in stored {
        let wanted_still = match target {
            Target::Book(_) => book_search::still_missing(pool, target).await?,
            Target::Comic(_) => !book_search::taken(pool, target).await?,
        };
        if !wanted_still {
            continue;
        }
        let best = book_search::best_first(pool, search_id).await?;
        for (release_id, title, _) in best.into_iter().take(GRAB_TRIES as usize) {
            let outcome =
                downloads::grab(pool, &pipeline.deluge, &pipeline.fetcher, release_id).await?;
            let (download_id, refused, try_next) = match outcome {
                Ok(download) => (Some(download.id), None, false),
                Err(
                    refused @ (Refused::Fetch(_)
                    | Refused::Deluge(_)
                    | Refused::NoLink
                    | Refused::FailedBefore(_)
                    | Refused::Blocklisted
                    | Refused::NotAccepted(_)),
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
    }
    Ok(())
}
