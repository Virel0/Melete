//! Searching indexers for a wanted movie, season or episode. Every result is checked to be that
//! title, decided on with the title's quality profile, and kept with its reasons, so it can be
//! shown why one was grabbed or not. Nothing is grabbed here; that's `downloads`.
//!
//! The title check fails closed: a release is only for a wanted title when its parsed title is
//! the wanted title (or TMDB's original title) once case, accents, punctuation and a leading
//! article are set aside, its year is the title's, and it's the kind of release searched for.
//! Against a file on disk that can't be judged, nothing is called better.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::db::unix_now;
use crate::profiles::decide::{Decision, Existing};
use crate::profiles::formats::Facts;
use crate::profiles::{self, App, Loaded};
use crate::release::{self, Episodes, Release};
use crate::torznab;

mod availability;
pub(crate) mod frame_rate;
mod indexer_params;
mod numbering;
mod on_disk;
mod shrink;
mod storing;
mod titles;
mod view;
mod wanted;

pub(crate) use availability::*;
pub(crate) use indexer_params::*;
pub(crate) use numbering::*;
#[cfg(test)]
use on_disk::*;
pub(crate) use on_disk::{OnDisk, Read, best_read, cutoff_unmet, file_name, judge_file, on_disk};
pub use shrink::Shrink;
pub(crate) use storing::store;
pub(crate) use titles::*;
pub use view::*;
pub(crate) use wanted::*;

/// Searches are kept this long, then removed with their decisions.
const KEEP_SECONDS: i64 = 30 * 24 * 3600;

/// What a search is for: a wanted movie, or a wanted series' season or episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A wanted movie, by its row id.
    Movie(i64),
    /// A season, or one episode of it.
    Series {
        /// The wanted series' row id.
        id: i64,
        /// The season number.
        season: i64,
        /// One episode; `None` for the whole season.
        episode: Option<i64>,
    },
}

/// Why a search couldn't start.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// There's no such wanted title.
    NotWanted,
    /// The title's quality profile isn't in Melete.
    NoProfile(String),
    /// No indexer is turned on.
    NoIndexers,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotWanted => f.write_str("no such wanted title"),
            Refused::NoProfile(why) => f.write_str(why),
            Refused::NoIndexers => {
                f.write_str("no indexers are turned on; import them from Prowlarr")
            }
        }
    }
}

/// What a search looks for.
#[derive(Debug, Default, Clone)]
pub(crate) struct Wanted {
    pub(crate) titles: Vec<String>,
    year: Option<i64>,
    pub(crate) imdb_id: Option<String>,
    pub(crate) tmdb_id: Option<i64>,
    pub(crate) tvdb_id: Option<i64>,
    original_language: Option<String>,
    profile: Option<String>,
    /// A profile chosen in Melete, used over `profile`.
    profile_id: Option<i64>,
    /// The adopted folder, for the file already on disk.
    pub(crate) movie_id: Option<i64>,
    pub(crate) series_id: Option<i64>,
    /// An anime series, whose packs are named as batches.
    pub(crate) anime: bool,
}

pub(crate) struct IndexerRow {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) api_key: String,
    pub(crate) categories: Vec<i64>,
    pub(crate) kind: torznab::Kind,
    /// Whether it goes through the proxy, and the torrents its results link to.
    pub(crate) proxy: bool,
    movie_params: Vec<String>,
    tv_params: Vec<String>,
}

/// How one indexer answered a search.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexerOutcome {
    /// The indexer's row id.
    pub indexer_id: i64,
    /// Its name when it was asked, kept if it's later removed.
    pub name: String,
    /// How many results it gave; 0 when it failed or wasn't asked.
    pub results: usize,
    /// Why it gave none: it failed, or wasn't asked (no categories for what was searched).
    /// Never holds its address or key. `None` when it answered.
    pub error: Option<String>,
}

/// Runs a search and stores it; returns its id.
pub async fn search(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
) -> anyhow::Result<Result<i64, Refused>> {
    search_with(pool, client, tmdb, target, &[], Narrow::None).await
}

/// Like [`search`], turning down releases by `group` (any case): the group of a copy in the
/// library without styled subtitles, so another release that has them can be chosen.
pub async fn search_avoiding(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
    group: &str,
) -> anyhow::Result<Result<i64, Refused>> {
    search_with(pool, client, tmdb, target, &[], Narrow::AvoidGroup(group)).await
}

/// Like [`search`], leaving out the indexers in `skip`: ones a search-all-missing run found at
/// their limit, so the run goes on with the rest.
pub async fn search_skipping(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
    skip: &[i64],
) -> anyhow::Result<Result<i64, Refused>> {
    search_with(pool, client, tmdb, target, skip, Narrow::None).await
}

/// [`search_skipping`] for a pack of the whole show in a season's search: it also asks each
/// indexer for the show with no season ([`show_query`]), for packs that name none.
pub async fn search_whole_show(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
    skip: &[i64],
) -> anyhow::Result<Result<i64, Refused>> {
    search_with(pool, client, tmdb, target, skip, Narrow::WholeShow).await
}

/// Like [`search_skipping`], for a smaller copy of what's on disk: releases are judged by the
/// profile without comparing them with the file there (they're meant to be smaller, not better),
/// and any above `shrink`'s height or size is turned down.
pub async fn search_shrinking(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
    skip: &[i64],
    shrink: Shrink,
) -> anyhow::Result<Result<i64, Refused>> {
    search_with(pool, client, tmdb, target, skip, Narrow::Shrink(shrink)).await
}

/// A rule a search adds to the profile's.
#[derive(Debug, Clone, Copy)]
enum Narrow<'a> {
    None,
    /// Turn down releases by this group: its copy in the library has no styled subtitles.
    AvoidGroup(&'a str),
    /// Judge without the file on disk, and turn down anything not small enough.
    Shrink(Shrink),
    /// Also ask for the show with no season.
    WholeShow,
}

async fn search_with(
    pool: &SqlitePool,
    client: &torznab::Client,
    tmdb: Option<&crate::tmdb::Client>,
    target: Target,
    skip: &[i64],
    narrow: Narrow<'_>,
) -> anyhow::Result<Result<i64, Refused>> {
    let started = unix_now();
    let Some(wanted) = load_wanted(pool, target).await? else {
        return Ok(Err(Refused::NotWanted));
    };
    let profile = match profile_for(pool, target, &wanted).await? {
        Ok(profile) => profile,
        Err(refused) => return Ok(Err(refused)),
    };
    let indexers: Vec<IndexerRow> = enabled_indexers(pool)
        .await?
        .into_iter()
        .filter(|i| !skip.contains(&i.id))
        .collect();
    if indexers.is_empty() {
        return Ok(Err(Refused::NoIndexers));
    }

    // Ask every indexer at once; an anime episode by its number from the first where it helps.
    let absolute = absolute_number(pool, &wanted, target).await?;
    let mut tasks = tokio::task::JoinSet::new();
    for (position, indexer) in indexers.iter().enumerate() {
        let params = by_absolute(params(indexer, &wanted, target), &wanted, absolute);
        let mut packs = pack_queries(indexer, &wanted, target);
        let whole = matches!(narrow, Narrow::WholeShow);
        packs.extend(show_query(indexer, &wanted, target).filter(|_| whole));
        let client = client.through(indexer.proxy);
        let (url, api_key, kind) = (indexer.url.clone(), indexer.api_key.clone(), indexer.kind);
        tasks.spawn(async move {
            let endpoint = torznab::Endpoint {
                url: &url,
                api_key: &api_key,
            };
            let result = match params {
                Ok(first) => ask(&client, kind, &endpoint, first, packs).await,
                Err(why) => Err(why),
            };
            (position, result)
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

    let items: Vec<(i64, &torznab::Item)> = outcomes
        .iter()
        .flatten()
        .flat_map(|(outcome, items)| items.iter().map(|item| (outcome.indexer_id, item)))
        .collect();
    let compare_with_disk = !matches!(narrow, Narrow::Shrink(_));
    let mut decided = decide_all(
        pool,
        tmdb,
        &wanted,
        &profile,
        target,
        &items,
        compare_with_disk,
    )
    .await?;
    for (_, item, decision) in &mut decided {
        let why = match narrow {
            Narrow::None | Narrow::WholeShow => None,
            Narrow::AvoidGroup(group) => by_group(&item.title, group),
            Narrow::Shrink(shrink) => shrink.rejection(&item.title, item.size),
        };
        if let Some(why) = why {
            decision.rejections.push(why);
            decision.accepted = false;
        }
    }
    let summary: Vec<&IndexerOutcome> = outcomes.iter().flatten().map(|(o, _)| o).collect();
    let search_id = store(
        pool,
        target,
        profile.profile.id,
        None,
        &summary,
        &decided,
        started,
    )
    .await?;
    Ok(Ok(search_id))
}

/// One indexer's answer to a search: its results for `first`, the search itself, with those for
/// `packs` after it, one at a time so an indexer isn't asked several things at once. A search for
/// packs that fails leaves the answer as it was.
async fn ask(
    client: &torznab::Client,
    kind: torznab::Kind,
    endpoint: &torznab::Endpoint<'_>,
    first: Vec<(&'static str, String)>,
    packs: Vec<Vec<(&'static str, String)>>,
) -> Result<Vec<torznab::Item>, String> {
    let send = |query: Vec<(&'static str, String)>| async move {
        let borrowed: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        client
            .search_as(kind, endpoint, &borrowed)
            .await
            .map_err(|err| err.to_string())
    };
    let mut items = send(first).await?;
    for pack in packs {
        match send(pack).await {
            Ok(more) => join_items(&mut items, more),
            Err(error) => tracing::debug!(%error, "a search for packs failed"),
        }
    }
    Ok(items)
}

/// `more` added to `items`, leaving out any already there: the same torrent (its info hash), or
/// the same name and size.
fn join_items(items: &mut Vec<torznab::Item>, more: Vec<torznab::Item>) {
    for item in more {
        let same = |known: &torznab::Item| match (&known.infohash, &item.infohash) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => known.title == item.title && known.size == item.size,
        };
        if !items.iter().any(same) {
            items.push(item);
        }
    }
}

/// Why a release is turned down when it's by `group`, the group being avoided.
fn by_group(title: &str, group: &str) -> Option<String> {
    let by = release::parse(title).group?;
    by.eq_ignore_ascii_case(group)
        .then(|| format!("by {by}, whose copy in the library has no styled subtitles"))
}

/// The wanted title's quality profile.
pub(crate) async fn profile_for(
    pool: &SqlitePool,
    target: Target,
    wanted: &Wanted,
) -> anyhow::Result<Result<Loaded, Refused>> {
    let (app, service) = match target {
        Target::Movie(_) => (App::Radarr, "movies".to_owned()),
        Target::Series { id, .. } => (
            App::Sonarr,
            profiles::service::of_wanted_series(pool, id).await?,
        ),
    };
    // A profile chosen in Melete; it's for this title's service (checked when chosen; one
    // chosen before the title moved between Series and Anime is passed over).
    if let Some(id) = wanted.profile_id
        && let Some(profile) = profiles::load(pool, id).await?
        && profile.profile.service == service
    {
        return Ok(Ok(profile));
    }
    let Some(profile_name) = wanted.profile.as_deref() else {
        return Ok(Err(Refused::NoProfile(
            "the title has no quality profile".into(),
        )));
    };
    let profile_id = profiles::service::named(pool, &service, profile_name).await?;
    Ok(match profile_id {
        Some(id) => profiles::load(pool, id).await?,
        None => None,
    }
    .ok_or_else(|| {
        Refused::NoProfile(format!(
            "the quality profile {profile_name:?} isn't imported; import {}'s profiles first",
            app.name()
        ))
    }))
}

/// Decides on every result for a target, before anything is written: each is checked to be
/// the wanted title and compared with what's on disk where it would go (all the episodes a
/// multi-episode release covers).
pub(crate) async fn decide_all<'a>(
    pool: &SqlitePool,
    tmdb: Option<&crate::tmdb::Client>,
    wanted: &Wanted,
    profile: &Loaded,
    target: Target,
    items: &[(i64, &'a torznab::Item)],
    compare_with_disk: bool,
) -> anyhow::Result<Vec<(i64, &'a torznab::Item, Decision)>> {
    let original = wanted.original_language.as_deref();
    let mut disk: HashMap<Option<(i64, i64, i64)>, OnDisk> = HashMap::new();
    let mut looked = Looked::default();
    let mut decided = Vec::new();
    // Whether the film can be out in each release's form yet.
    let out = match target {
        Target::Movie(_) => dates(pool, wanted.tmdb_id).await?,
        Target::Series { .. } => None,
    };
    // A film made up to a high frame rate; never a series, where 50 and 59.94 are normal.
    let no_converted_frame_rate = match target {
        Target::Movie(_) => frame_rate::turned_down(pool, wanted.tmdb_id).await?,
        Target::Series { .. } => false,
    };
    let minimum =
        Minimum::parse(&profile.profile.minimum_availability).unwrap_or(Minimum::Released);
    for &(indexer_id, item) in items {
        let parsed = release::parse(&item.title);
        // Where it goes; renumbered when it's numbered from the first episode.
        let mut episodes = parsed.episodes.clone();
        let facts = Facts::new(&item.title, &parsed, item.size, &item.flags, original);
        let mut mismatch = mismatch(&parsed, wanted, target);
        if let Some(reason) = mismatch.take() {
            mismatch = match second_look(pool, tmdb, wanted, target, &parsed, &mut looked).await? {
                Look::Lifted => None,
                // Numbered from the first episode: judged, and compared with what's on disk,
                // as the season and episodes it maps to.
                Look::Renumbered(renumbered) => {
                    episodes = renumbered;
                    None
                }
                Look::Kept(None) => Some(reason),
                Look::Kept(Some(note)) => Some(format!("{reason} ({note})")),
            };
        }
        let place = match (target, &episodes) {
            (Target::Movie(_), _) => Some(None),
            (
                Target::Series {
                    episode: Some(_), ..
                },
                Episodes::Standard { season, episodes },
            ) => {
                let (first, last) = (episodes.iter().min(), episodes.iter().max());
                first.zip(last).map(|(f, l)| Some((*season, *f, *l)))
            }
            _ => None,
        };
        let mut decision = match place.filter(|_| mismatch.is_none() && compare_with_disk) {
            Some(key) => {
                let state = match disk.entry(key) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(new) => new.insert(on_disk(pool, profile, wanted, key).await?),
                };
                match state {
                    OnDisk::Nothing => profile.decide(&facts, None),
                    OnDisk::File(existing) => profile.decide(&facts, Some(existing)),
                    OnDisk::Unclear(why) => {
                        let mut decision = profile.decide(&facts, None);
                        decision.rejections.push(why.clone());
                        decision.accepted = false;
                        decision
                    }
                }
            }
            None => profile.decide(&facts, None),
        };
        if let Some(reason) = mismatch {
            decision.rejections.insert(0, reason);
            decision.accepted = false;
        }
        if let Some(why) = out
            .as_ref()
            .and_then(|d| refusal(minimum, d, parsed.source))
        {
            decision.rejections.push(why);
            decision.accepted = false;
        }
        if no_converted_frame_rate && let Some(why) = frame_rate::rejection(&item.title) {
            decision.rejections.push(why);
            decision.accepted = false;
        }
        decided.push((indexer_id, item, decision));
    }
    Ok(decided)
}

#[cfg(test)]
mod tests;
