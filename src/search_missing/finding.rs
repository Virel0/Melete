//! What's missing in an area, and whether it still is when its turn comes.

use super::*;
use crate::soulseek_again::Again;

/// One search a run makes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Item {
    Movie {
        id: i64,
        title: String,
    },
    Season {
        id: i64,
        title: String,
        season: i64,
    },
    /// A pack of the whole show, looked for in the search for `season`, its first season
    /// missing episodes; that season's own packs and episodes when there's none.
    Show {
        id: i64,
        title: String,
        season: i64,
    },
    /// One episode: searched for an upgrade, or missing from a season no pack was found for.
    Episode {
        id: i64,
        title: String,
        season: i64,
        episode: i64,
    },
    Album {
        id: i64,
        title: String,
    },
    /// A wanted book, audiobook or comic.
    Book {
        target: book_search::Target,
        title: String,
    },
    Song {
        id: i64,
        title: String,
    },
}

impl Item {
    /// The wanted movie, series or album it's for.
    pub(super) fn wanted_id(&self) -> i64 {
        match *self {
            Item::Movie { id, .. }
            | Item::Season { id, .. }
            | Item::Show { id, .. }
            | Item::Episode { id, .. }
            | Item::Album { id, .. }
            | Item::Song { id, .. } => id,
            Item::Book { target, .. } => target.id(),
        }
    }

    pub(super) fn name(&self) -> String {
        match self {
            Item::Movie { title, .. }
            | Item::Album { title, .. }
            | Item::Book { title, .. }
            | Item::Song { title, .. } => title.clone(),
            Item::Season { title, season, .. } => format!("{title}, season {season}"),
            Item::Show { title, .. } => format!("{title}, the whole show"),
            Item::Episode {
                title,
                season,
                episode,
                ..
            } => format!("{title}, season {season} episode {episode}"),
        }
    }

    /// The search an item makes, for a movie or series.
    pub(super) fn target(&self) -> Option<Target> {
        match *self {
            Item::Movie { id, .. } => Some(Target::Movie(id)),
            Item::Season { id, season, .. } | Item::Show { id, season, .. } => {
                Some(Target::Series {
                    id,
                    season,
                    episode: None,
                })
            }
            Item::Episode {
                id,
                season,
                episode,
                ..
            } => Some(Target::Series {
                id,
                season,
                episode: Some(episode),
            }),
            Item::Album { .. } | Item::Book { .. } | Item::Song { .. } => None,
        }
    }
}

/// What the run has to do in the area now, for the titles of its scope.
pub(super) async fn to_do(
    pool: &SqlitePool,
    area: Area,
    goal: Goal,
    scope: Scope,
) -> anyhow::Result<Vec<Item>> {
    let mut items = match goal {
        Goal::Missing => missing(pool, area).await?,
        Goal::CutoffUnmet => below_cutoff(pool, area).await?,
    };
    match scope {
        Scope::Area => {}
        Scope::Library(library) => {
            let titles = in_library(pool, area, library).await?;
            items.retain(|item| titles.contains(&item.wanted_id()));
        }
        Scope::Show(show) => items.retain(|item| item.wanted_id() == show),
    }
    Ok(items)
}

/// The wanted titles of the area that belong to `library`: by their folder's library, or,
/// without a folder yet, by the library their new files go to.
async fn in_library(
    pool: &SqlitePool,
    area: Area,
    library: i64,
) -> sqlx::Result<std::collections::HashSet<i64>> {
    let query = match area {
        Area::Movies => {
            "SELECT w.id FROM wanted_movies w
             WHERE coalesce((SELECT m.library_id FROM movies m WHERE m.id = w.movie_id), w.library_id) = ?"
        }
        Area::Series => {
            "SELECT w.id FROM wanted_series w
             WHERE coalesce((SELECT s.library_id FROM series s WHERE s.id = w.series_id), w.library_id) = ?"
        }
        // Music and books aren't swept by library.
        Area::Albums | Area::Books | Area::Songs => return Ok(Default::default()),
    };
    Ok(sqlx::query_scalar(query)
        .bind(library)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect())
}

/// Whether an item still needs its search when its turn comes.
pub(super) async fn still_to_do(
    pool: &SqlitePool,
    goal: Goal,
    item: &Item,
) -> anyhow::Result<bool> {
    match goal {
        Goal::Missing => still_missing(pool, item).await,
        Goal::CutoffUnmet => still_below_cutoff(pool, item).await,
    }
}

/// What's missing in the area now.
pub(super) async fn missing(pool: &SqlitePool, area: Area) -> anyhow::Result<Vec<Item>> {
    let mut items = Vec::new();
    match area {
        Area::Movies => {
            let movies: Vec<(i64, String)> = sqlx::query_as(
                "SELECT id, title FROM wanted_movies WHERE monitored = 1 ORDER BY added_at, id",
            )
            .fetch_all(pool)
            .await?;
            for (id, title) in movies {
                if still_missing(
                    pool,
                    &Item::Movie {
                        id,
                        title: title.clone(),
                    },
                )
                .await?
                {
                    items.push(Item::Movie { id, title });
                }
            }
        }
        Area::Series => {
            let series: Vec<(i64, String)> = sqlx::query_as(
                "SELECT id, title FROM wanted_series WHERE monitored = 1 ORDER BY added_at, id",
            )
            .fetch_all(pool)
            .await?;
            for (id, title) in series {
                let seasons = progress::seasons(pool, id).await?;
                let mut whole = whole_show_wanted(&seasons);
                for season in seasons.iter().filter(|s| season_missing(s)) {
                    let (title, season) = (title.clone(), season.season);
                    // The whole show is looked for first, in its first missing season's search.
                    items.push(if std::mem::take(&mut whole) {
                        Item::Show { id, title, season }
                    } else {
                        Item::Season { id, title, season }
                    });
                }
            }
        }
        Area::Albums => {
            for album in album_search::monitored(pool).await? {
                if !album_search::taken(pool, album.id).await? {
                    items.push(Item::Album {
                        id: album.id,
                        title: format!("{} by {}", album.title, album.artist),
                    });
                }
            }
        }
        Area::Books => {
            let client = book_search::mangaupdates_client(pool).await?;
            book_search::follow_new_volumes(pool, client.as_deref()).await?;
            items.extend(
                book_search::missing(pool)
                    .await?
                    .into_iter()
                    .map(|(target, title)| Item::Book { target, title }),
            );
        }
        Area::Songs => items = missing_songs(pool).await?,
    }
    Ok(items)
}

/// Every wanted song that isn't in the library or on its way, the newest wanted first.
async fn missing_songs(pool: &SqlitePool) -> anyhow::Result<Vec<Item>> {
    let songs: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, title || ' by ' || artist FROM wanted_songs ORDER BY added_at DESC, id DESC",
    )
    .fetch_all(pool)
    .await?;
    let ids = songs.iter().map(|(id, _)| *id).collect();
    let missing = crate::soulseek_again::not_had(pool, ids).await?;
    Ok(songs
        .into_iter()
        .filter(|(id, _)| missing.contains(&Again::Song(*id)))
        .map(|(id, title)| Item::Song { id, title })
        .collect())
}

/// A monitored season still missing episodes with nothing on its way. Specials are left out,
/// as an approved request leaves them; a season whose episodes TMDB hasn't listed counts only
/// while none of it is on disk, since what's missing from it can't be told.
pub(super) fn season_missing(season: &progress::SeasonProgress) -> bool {
    season.season > 0
        && season.step == Step::Searching
        && (season.episodes.is_some() || season.in_library == 0)
}

/// Whether a pack of the whole show is looked for first: at least half the episodes TMDB lists
/// for its monitored seasons (specials aside) are missing, from two seasons or more.
pub(super) fn whole_show_wanted(seasons: &[progress::SeasonProgress]) -> bool {
    let monitored = || seasons.iter().filter(|s| s.season > 0 && s.monitored);
    let listed: i64 = monitored().filter_map(|s| s.episodes).sum();
    let missing: i64 = monitored()
        .filter_map(|s| s.episodes.map(|aired| (aired - s.in_library).max(0)))
        .sum();
    let short = monitored().filter(|s| season_missing(s)).count();
    listed > 0 && missing * 2 >= listed && short >= 2
}

/// Whether it's still missing, since a sync or a request may have grabbed it meanwhile.
pub(super) async fn still_missing(pool: &SqlitePool, item: &Item) -> anyhow::Result<bool> {
    Ok(match item {
        Item::Movie { id, .. } => {
            progress::of(pool, "movie", *id).await?.map(|p| p.step) == Some(Step::Searching)
        }
        Item::Season { id, season, .. } | Item::Show { id, season, .. } => {
            progress::seasons(pool, *id)
                .await?
                .iter()
                .any(|s| s.season == *season && season_missing(s))
        }
        Item::Album { id, .. } => {
            let monitored: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM wanted_albums w JOIN wanted_artists a
                                ON a.id = w.wanted_artist_id
                                WHERE w.id = ? AND w.monitored = 1 AND a.monitored = 1)",
            )
            .bind(id)
            .fetch_one(pool)
            .await?;
            monitored && !album_search::taken(pool, *id).await?
        }
        Item::Book { target, .. } => book_search::still_missing(pool, *target).await?,
        Item::Song { id, .. } => !crate::soulseek_again::not_had(pool, vec![*id])
            .await?
            .is_empty(),
        // One episode of a season no pack was found for.
        Item::Episode {
            id,
            season,
            episode,
            ..
        } => {
            let monitored: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM wanted_series w JOIN wanted_seasons s
                                ON s.wanted_series_id = w.id
                                WHERE w.id = ? AND w.monitored = 1 AND s.season = ?
                                  AND s.monitored = 1)",
            )
            .bind(id)
            .bind(season)
            .fetch_one(pool)
            .await?;
            monitored
                && crate::rss::missing_episodes(pool, *id, *season)
                    .await?
                    .contains(episode)
        }
    })
}

/// When a missing season's search grabbed nothing, as for a season still airing that no pack
/// holds yet: each of its missing episodes, to search for on its own.
pub(super) async fn episodes_instead(pool: &SqlitePool, item: &Item) -> anyhow::Result<Vec<Item>> {
    let (Item::Season { id, title, season } | Item::Show { id, title, season }) = item else {
        return Ok(Vec::new());
    };
    Ok(crate::rss::missing_episodes(pool, *id, *season)
        .await?
        .into_iter()
        .map(|episode| Item::Episode {
            id: *id,
            title: title.clone(),
            season: *season,
            episode,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn season(
        season: i64,
        monitored: bool,
        episodes: Option<i64>,
        in_library: i64,
    ) -> progress::SeasonProgress {
        progress::SeasonProgress {
            name: None,
            season,
            monitored,
            episodes,
            in_library,
            step: if episodes.is_some_and(|e| in_library >= e) {
                Step::InLibrary
            } else {
                Step::Searching
            },
            percent: None,
            dead: false,
        }
    }

    #[test]
    fn the_whole_show_is_looked_for_when_most_of_it_is_missing_from_two_seasons() {
        // Half of 20 missing, from two seasons.
        assert!(whole_show_wanted(&[
            season(1, true, Some(10), 5),
            season(2, true, Some(10), 5)
        ]));
        // Under half missing.
        assert!(!whole_show_wanted(&[
            season(1, true, Some(10), 6),
            season(2, true, Some(10), 5)
        ]));
        // All missing, but from one season: its own pack's job.
        assert!(!whole_show_wanted(&[
            season(1, true, Some(10), 10),
            season(2, true, Some(10), 0)
        ]));
        // Specials and unmonitored seasons aside.
        assert!(!whole_show_wanted(&[
            season(0, true, Some(30), 0),
            season(1, true, Some(10), 10),
            season(2, true, Some(10), 0),
            season(3, false, Some(10), 0),
        ]));
        // Nothing TMDB lists to judge by.
        assert!(!whole_show_wanted(&[
            season(1, true, None, 0),
            season(2, true, None, 0)
        ]));
    }
}
