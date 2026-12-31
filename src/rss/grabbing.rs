//! Grabbing from an RSS sync: the best accepted release for a title or album, and whether anything
//! is on disk or on its way where it goes.

use super::*;

mod occupied;
mod order;
mod parts;
mod whole;
pub(in crate::rss) use occupied::{UNSETTLED, occupied};
pub(in crate::rss) use order::{accepted, dual_audio_first, fewer_seasons_first};
use parts::Parts;
pub(crate) use whole::grab_whole_show;

/// Held from looking at what's on disk or on its way for a title until its grab is recorded: an
/// RSS sync, a request and a search for what's missing run side by side, and two of them finding
/// different releases of one movie would otherwise both see nothing there and fetch both.
static CHOOSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A grab an RSS sync made or tried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grabbed {
    /// The result's row id (its decision's).
    pub release_id: i64,
    /// The release name.
    pub title: String,
    /// It replaces files on disk once confirmed.
    #[serde(default)]
    pub upgrade: bool,
    /// The download it started; `None` when it was refused.
    pub download_id: Option<i64>,
    /// Why it wasn't grabbed.
    pub refused: Option<String>,
}

/// What a grab for a title has to say beside what it grabbed.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// Why releases were passed over for what's on disk or on its way, best first.
    pub(crate) passed_over: Vec<String>,
    /// What was taken from a season pack taken in part ("took episodes 6, 7 from a pack...").
    pub(crate) took: Option<String>,
}

impl Said {
    /// Says what was taken from a pack taken in part, after what was taken from another part of
    /// the season.
    fn took(&mut self, part: &packs::Part) {
        self.took = Some(match self.took.take() {
            Some(took) => format!("{took}; {}", part.said()),
            None => part.said(),
        });
    }
}

/// Grabs the best accepted release of any search for `target`, as a sync would (requests do,
/// once approved).
pub(crate) async fn grab_for(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    target: Target,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<Said> {
    match search::load_wanted(pool, target).await? {
        Some(wanted) => grab_best(pool, pipeline, target, &wanted, search_id, grabbed).await,
        None => Ok(Said::default()),
    }
}

/// Grabs the best accepted release of each search a sync kept: the titles', then the albums'.
pub(super) async fn grab_all(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    candidates: &[Candidate],
    stored: &[(Target, usize, i64)],
    stored_albums: &[(i64, i64)],
) -> anyhow::Result<Vec<Grabbed>> {
    let mut grabbed = Vec::new();
    for (target, n, search_id) in stored {
        grab_best(
            pool,
            pipeline,
            *target,
            &candidates[*n].wanted,
            *search_id,
            &mut grabbed,
        )
        .await?;
    }
    for (album_id, search_id) in stored_albums {
        grab_album(pool, pipeline, *album_id, *search_id, &mut grabbed).await?;
    }
    Ok(grabbed)
}

/// Grabs the best accepted release of a sync's search for `target`, when [`grab_kind`] allows.
pub(super) async fn grab_best(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    target: Target,
    wanted: &Wanted,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<Said> {
    let _choosing = CHOOSING.lock().await;
    let mut said = Said::default();
    // Its downloads kept failing the running-time check: nothing more until an admin looks.
    if crate::runtime_checks::stopped(pool, crate::runtime_checks::title_of(target)).await? {
        return Ok(said);
    }
    let mut best = accepted(pool, search_id).await?;
    fewer_seasons_first(&mut best);
    dual_audio_first(&mut best, wanted);
    let before = grabbed.len();
    grab_first(pool, pipeline, (target, wanted), best, grabbed, &mut said).await?;
    // No pack of the season grabbed: the single episodes the search found, for those missing.
    let took_pack = grabbed[before..].iter().any(|g| g.download_id.is_some());
    if let Target::Series {
        id,
        season,
        episode: None,
    } = target
        && !took_pack
    {
        super::episodes::one_by_one(
            pool,
            pipeline,
            (id, season),
            wanted,
            search_id,
            grabbed,
            &mut said,
        )
        .await?;
    }
    Ok(said)
}

/// Grabs the first of `best` [`grab_kind`] allows, trying the next when the indexer or Deluge
/// fails for one; a season taken in parts goes on until its parts are all taken.
pub(super) async fn grab_first(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    (target, wanted): (Target, &Wanted),
    best: Vec<(i64, String, String)>,
    grabbed: &mut Vec<Grabbed>,
    said: &mut Said,
) -> anyhow::Result<()> {
    let mut parts = Parts::default();
    for (n, (release_id, title, decision)) in best.into_iter().enumerate() {
        let part = Parts::of(target, &title);
        if !parts.tries(n, part) {
            continue;
        }
        // Accepted against a file there means better than it, below the cutoff.
        let decision: serde_json::Value = serde_json::from_str(&decision)?;
        let kind = match grab_kind(pool, target, wanted, &title, &decision).await? {
            Ok(kind) => kind,
            Err(why) => {
                said.passed_over.push(why);
                continue;
            }
        };
        let (upgrade, only) = match &kind {
            Kind::New => (false, None),
            Kind::Upgrade => (true, None),
            Kind::Part(part) => (
                !part.replaces.is_empty(),
                Some(downloads::Only {
                    episodes: &part.episodes,
                    replaces: &part.replaces,
                    others: &part.others,
                }),
            ),
        };
        let outcome =
            downloads::grab_only(pool, &pipeline.deluge, &pipeline.fetcher, release_id, only)
                .await?;
        let (download_id, refused, try_next) = match outcome {
            Ok(download) => {
                if let Kind::Part(part) = &kind {
                    said.took(part);
                }
                (Some(download.id), None, false)
            }
            // The indexer or Deluge failed for this one, or it's being streamed: the next may do.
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
        let got = download_id.is_some();
        grabbed.push(Grabbed {
            release_id,
            title,
            upgrade,
            download_id,
            refused,
        });
        if !try_next && !parts.done(part, got) {
            break;
        }
    }
    Ok(())
}

/// A release listed in music categories only.
pub(super) fn is_music(item: &torznab::Item) -> bool {
    !item.categories.is_empty() && item.categories.iter().all(|c| (3000..4000).contains(c))
}

/// Grabs the best accepted release of a sync's search for a wanted album, when the album
/// isn't on disk and nothing is downloading for it.
pub(super) async fn grab_album(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    album_id: i64,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<()> {
    let _choosing = crate::artist_search::CHOOSING.lock().await;
    if album_search::taken(pool, album_id).await? {
        return Ok(());
    }
    let best: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, title FROM release_decisions WHERE search_id = ? AND accepted = 1
           AND lower(title) NOT IN (SELECT lower(title) FROM blocklist)
         ORDER BY json_extract(decision, '$.rank') DESC NULLS LAST, seeders DESC NULLS LAST, id
         LIMIT ?",
    )
    .bind(search_id)
    .bind(GRAB_TRIES)
    .fetch_all(pool)
    .await?;
    for (release_id, title) in best {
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
    Ok(())
}

/// A release as parsed, a series' one numbered from the first episode renumbered by the order
/// the series follows (as searches and syncs judged it); why not, when it can't be mapped or
/// maps outside the season it was found for.
async fn placed(
    pool: &SqlitePool,
    target: Target,
    wanted: &Wanted,
    title: &str,
) -> anyhow::Result<Result<Release, String>> {
    let mut release = release::parse(title);
    let Target::Series { season, .. } = target else {
        return Ok(Ok(release));
    };
    release.episodes = match search::numbered_in_order(pool, wanted, &release.episodes).await? {
        Ok(Episodes::Standard { season: s, .. }) if s != season => {
            return Ok(Err(format!(
                "as numbered it's in season {s}, not season {season}"
            )));
        }
        Ok(episodes) => episodes,
        Err(why) => {
            return Ok(Err(format!(
                "it's numbered from the first episode and can't be matched to an episode ({why})"
            )));
        }
    };
    Ok(Ok(release))
}

/// How a release may be grabbed.
#[derive(Debug)]
pub(super) enum Kind {
    /// Nothing is where it goes.
    New,
    /// It replaces exactly the files there.
    Upgrade,
    /// A season pack, for the episodes of its season it's taken for.
    Part(Part),
}

/// How a release may be grabbed: nothing is where it goes, or it's an upgrade of exactly the
/// files there, with nothing on the way or unsettled, or it's a season pack taken in part
/// ([`packs`]) when some of its season is there or on its way. A part of a season ("Season 3
/// Part 2") goes by [`packs::part_kind`]. One numbered from the first
/// episode goes where the order the series follows puts it, and isn't grabbed when it can't be
/// placed. `Err` says why it may not be.
pub(super) async fn grab_kind(
    pool: &SqlitePool,
    target: Target,
    wanted: &Wanted,
    title: &str,
    decision: &serde_json::Value,
) -> anyhow::Result<Result<Kind, String>> {
    let release = match placed(pool, target, wanted, title).await? {
        Ok(release) => release,
        Err(why) => return Ok(Err(why)),
    };
    // A part of the season: it holds some of the season, which part of it its name doesn't say.
    if let (Target::Series { id, season, .. }, &Episodes::SeasonPart { season: s, part }) =
        (target, &release.episodes)
    {
        if s != season {
            return Ok(Err(format!("it's of season {s}, not season {season}")));
        }
        return packs::part_kind(pool, (id, season, part), wanted, &release, decision).await;
    }
    let here = occupied(pool, target, wanted, &release).await?;
    let nothing_here = here.files == 0 && here.downloads == 0;
    // A pack of several seasons is taken for every monitored season it adds to, so it's
    // downloaded once for them all; when what it adds can't be told and nothing of the season is
    // here, it's taken whole for the season, as any release is.
    if let (Target::Series { id, season, .. }, Episodes::Seasons(seasons)) =
        (target, &release.episodes)
        && (seasons.len() > 1 || !nothing_here)
    {
        let part =
            packs::part_of_seasons(pool, id, season, seasons, wanted, &release, decision).await?;
        return Ok(match part {
            Ok(part) => Ok(Kind::Part(part)),
            Err(_) if nothing_here => Ok(Kind::New),
            Err(why) => Err(why),
        });
    }
    if nothing_here {
        return Ok(Ok(Kind::New));
    }
    if here.unsettled > 0 {
        return Ok(Err(
            "a download for it is still on its way or not yet in the library".into(),
        ));
    }
    if here.files == 0 {
        return Ok(Err("a download for it was brought in already".into()));
    }
    let (movie, series, season) = match target {
        Target::Movie(id) => (Some(id), None, None),
        Target::Series { id, season, .. } => (None, Some(id), Some(season)),
    };
    let replaced = crate::upgrades::replaced_by(pool, movie, series, season, title).await?;
    // Every file there is one it replaces: none in another folder, none left beside it.
    Ok(
        if !replaced.is_empty() && replaced.len() as i64 == here.files {
            Ok(Kind::Upgrade)
        } else {
            Err(
                "it's on disk already, and this release wouldn't replace exactly the files there"
                    .into(),
            )
        },
    )
}
