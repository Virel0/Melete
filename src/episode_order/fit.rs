//! How well each of a series' groups fits its files, choosing one by itself when one holds every
//! file's episode with the fewest others, and the closest to suggest otherwise.

use super::*;

/// One of a series' episode groups, as offered to an admin.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offered {
    /// TMDB's id for the group.
    pub group_id: String,
    pub name: String,
    /// TMDB's type: 1 original air date, 2 absolute, 3 DVD, 4 digital, 5 story arc,
    /// 6 production, 7 TV.
    pub kind: Option<i64>,
    /// Its seasons, specials left out, with how many episodes each has.
    pub seasons: Vec<SeasonCount>,
    /// Whether it has exactly the seasons and episodes the files have.
    pub exact: bool,
    /// How many of the files' episodes it has.
    pub covered: usize,
}

/// A season and how many episodes it has.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeasonCount {
    pub season: i64,
    pub episodes: usize,
}

/// A fetched group's seasons, of the episodes TMDB lists for the series.
struct Group {
    id: String,
    name: String,
    kind: Option<i64>,
    seasons: Seasons,
}

/// A group's id, name and type, with one of its episodes (season, episode) when it has any.
type GroupRow = (String, String, Option<i64>, Option<i64>, Option<i64>);

async fn groups(conn: &mut sqlx::SqliteConnection, tmdb_id: i64) -> sqlx::Result<Vec<Group>> {
    let rows: Vec<GroupRow> = sqlx::query_as(
        "SELECT g.id, g.name, g.kind, x.season, x.episode FROM tmdb_episode_groups g
         LEFT JOIN (SELECT ge.group_id, ge.season, ge.episode FROM tmdb_episode_group_episodes ge
                    JOIN tmdb_episodes e
                        ON e.series_tmdb_id = ?1 AND e.tmdb_id = ge.episode_tmdb_id
                    WHERE ge.season > 0) x ON x.group_id = g.id
         WHERE g.series_tmdb_id = ?1 AND g.fetched_at IS NOT NULL
         ORDER BY g.id",
    )
    .bind(tmdb_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut groups: Vec<Group> = Vec::new();
    for (id, name, kind, season, episode) in rows {
        if groups.last().is_none_or(|g| g.id != id) {
            groups.push(Group {
                id,
                name,
                kind,
                seasons: Seasons::new(),
            });
        }
        if let (Some(season), Some(episode), Some(group)) = (season, episode, groups.last_mut()) {
            group.seasons.entry(season).or_default().insert(episode);
        }
    }
    Ok(groups)
}

fn covered(files: &Seasons, seasons: &Seasons) -> usize {
    files
        .iter()
        .map(|(s, episodes)| {
            seasons
                .get(s)
                .map_or(0, |has| episodes.intersection(has).count())
        })
        .sum()
}

fn total(seasons: &Seasons) -> usize {
    seasons.values().map(BTreeSet::len).sum()
}

fn offer(group: &Group, files: &Seasons) -> Offered {
    Offered {
        group_id: group.id.clone(),
        name: group.name.clone(),
        kind: group.kind,
        seasons: group
            .seasons
            .iter()
            .map(|(&season, e)| SeasonCount {
                season,
                episodes: e.len(),
            })
            .collect(),
        exact: !files.is_empty() && group.seasons == *files,
        covered: covered(files, &group.seasons),
    }
}

/// The series' files as a group would number them, as a switch to it would
/// ([`crate::library::absolute::place`]): the season and episode each one's name gives, and the
/// number from the first episode it gives; and the seasons its names number from the first.
struct Numbered {
    files: Vec<(Option<crate::library::parse::EpisodeNumber>, Option<i64>)>,
    continuing: BTreeSet<i64>,
}

async fn numbered(conn: &mut sqlx::SqliteConnection, tmdb_id: i64) -> sqlx::Result<Numbered> {
    let paths: Vec<String> = sqlx::query_scalar(
        "SELECT f.rel_path FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE s.match_tmdb_id = ? AND s.missing_since IS NULL AND f.missing_since IS NULL",
    )
    .bind(tmdb_id)
    .fetch_all(&mut *conn)
    .await?;
    let files: Vec<_> = paths
        .iter()
        .map(|path| crate::library::absolute::named(path))
        .filter(|(named, given)| named.is_some() || given.is_some())
        .collect();
    let continuing = crate::library::absolute::continuing(files.iter().filter_map(|(n, _)| {
        n.as_ref()
            .map(|n| (n.season, n.episode, n.episode_end.unwrap_or(n.episode)))
    }));
    Ok(Numbered { files, continuing })
}

/// The episodes the files would be in the group, specials left out.
fn in_group(numbered: &Numbered, group: &Group) -> Seasons {
    let list: Vec<(i64, i64)> = group
        .seasons
        .iter()
        .flat_map(|(s, episodes)| episodes.iter().map(move |e| (*s, *e)))
        .collect();
    let mut seasons = Seasons::new();
    for (named, given) in &numbered.files {
        let continues = named
            .as_ref()
            .is_some_and(|n| numbered.continuing.contains(&n.season));
        let (placed, _) =
            crate::library::absolute::place(named.as_ref(), *given, (true, continues), &list);
        if let Some((season, first, last, _)) = placed.filter(|p| p.0 > 0) {
            let last = last.unwrap_or(first).min(first + 99);
            seasons.entry(season).or_default().extend(first..=last);
        }
    }
    seasons
}

/// [`offer`], with how many of the files' episodes the group holds as it would number them.
fn offer_numbered(group: &Group, files: &Seasons, numbered: &Numbered) -> Offered {
    Offered {
        covered: covered(&in_group(numbered, group), &group.seasons),
        ..offer(group, files)
    }
}

/// The series' fetched groups, each with how it fits the files.
pub async fn offered(pool: &SqlitePool, tmdb_id: i64) -> sqlx::Result<Vec<Offered>> {
    let mut conn = pool.acquire().await?;
    let files = file_episodes(&mut conn, tmdb_id).await?;
    let numbered = numbered(&mut conn, tmdb_id).await?;
    let groups = groups(&mut conn, tmdb_id).await?;
    Ok(groups
        .iter()
        .map(|g| offer_numbered(g, &files, &numbered))
        .collect())
}

/// The group closest to the files: the one holding most of their episodes (more than TMDB's own
/// order does), then the one with fewest episodes beyond them, then by id.
fn closest<'a>(files: &Seasons, tmdb: &Seasons, groups: &'a [Group]) -> Option<&'a Group> {
    let own = covered(files, tmdb);
    groups
        .iter()
        .filter(|g| covered(files, &g.seasons) > own)
        .min_by_key(|g| {
            let has = covered(files, &g.seasons);
            (usize::MAX - has, total(&g.seasons) - has, g.id.clone())
        })
}

/// The group to suggest for a series that follows TMDB's own order because nobody chose, when
/// its files use seasons that order doesn't have.
pub async fn suggestion(pool: &SqlitePool, tmdb_id: i64) -> sqlx::Result<Option<Offered>> {
    let chosen: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM series_orders WHERE series_tmdb_id = ?")
            .bind(tmdb_id)
            .fetch_optional(pool)
            .await?;
    if chosen.is_some() {
        return Ok(None);
    }
    let mut conn = pool.acquire().await?;
    let files = file_episodes(&mut conn, tmdb_id).await?;
    let tmdb = tmdb_seasons(&mut conn, tmdb_id).await?;
    if !needs_another(&files, &tmdb) {
        return Ok(None);
    }
    let groups = groups(&mut conn, tmdb_id).await?;
    let numbered = numbered(&mut conn, tmdb_id).await?;
    Ok(closest(&files, &tmdb, &groups).map(|g| offer_numbered(g, &files, &numbered)))
}

/// Switches each series nobody chose an order for whose files use seasons TMDB's own order
/// doesn't have to the group holding every one of the files' episodes with the fewest others,
/// when exactly one does ([`decide_one`]). Returns how many it switched.
pub async fn decide(pool: &SqlitePool) -> anyhow::Result<usize> {
    let series: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT s.match_tmdb_id FROM series s
         WHERE s.missing_since IS NULL AND s.match_tmdb_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM series_orders o WHERE o.series_tmdb_id = s.match_tmdb_id)
           AND EXISTS (SELECT 1 FROM tmdb_episode_groups g
                       WHERE g.series_tmdb_id = s.match_tmdb_id AND g.fetched_at IS NOT NULL)",
    )
    .fetch_all(pool)
    .await?;
    let mut switched = 0;
    for tmdb_id in series {
        // One series' trouble doesn't stop the rest.
        match decide_one(pool, tmdb_id).await {
            Ok(true) => switched += 1,
            Ok(false) => {}
            Err(err) => tracing::warn!(
                tmdb_id,
                error = format!("{err:#}"),
                "couldn't choose a series' episode order; will try again next run"
            ),
        }
    }
    Ok(switched)
}

/// How usual it is for files to be named by a group, the most usual lowest: by TheTVDB's seasons
/// (which Sonarr names files by) when its name says so, then by the seasons it aired in, then as
/// it's streamed, then as it's on disc; None for the rest, which files are hardly named by.
fn usualness(group: &Group) -> Option<u8> {
    match group.kind {
        _ if group.name.to_lowercase().contains("tvdb") => Some(0),
        Some(1 | 6 | 7) => Some(1),
        Some(4) => Some(2),
        Some(3) => Some(3),
        _ => None,
    }
}

/// Of groups that fit the files as well as each other, the one files are most usually named by;
/// None when no one group is.
fn usual<'a>(groups: &[&'a Group]) -> Option<&'a Group> {
    if let [only] = groups {
        return Some(only);
    }
    let first = groups.iter().filter_map(|g| usualness(g)).min()?;
    let mut usual = groups.iter().filter(|g| usualness(g) == Some(first));
    match (usual.next(), usual.next()) {
        (Some(group), None) => Some(group),
        _ => None,
    }
}

/// Switches one series to the group holding every one of its files' episodes with the fewest
/// seasons of none of them, then the fewest other episodes (not on disk, such as ones not out
/// yet); of those with as few, the one files are most usually named by ([`usual`]), and none
/// when there's no telling. Whether it did.
async fn decide_one(pool: &SqlitePool, tmdb_id: i64) -> anyhow::Result<bool> {
    let mut conn = pool.acquire().await?;
    let files = file_episodes(&mut conn, tmdb_id).await?;
    let tmdb = tmdb_seasons(&mut conn, tmdb_id).await?;
    if !needs_another(&files, &tmdb) {
        return Ok(false);
    }
    let groups = groups(&mut conn, tmdb_id).await?;
    drop(conn);
    let all = total(&files);
    let holding: Vec<&Group> = groups
        .iter()
        .filter(|g| covered(&files, &g.seasons) == all)
        .collect();
    let others = |g: &Group| {
        let empty = g.seasons.keys().filter(|s| !files.contains_key(s)).count();
        (empty, total(&g.seasons))
    };
    let Some(fewest) = holding.iter().map(|g| others(g)).min() else {
        return Ok(false);
    };
    let fewest: Vec<&Group> = holding
        .into_iter()
        .filter(|g| others(g) == fewest)
        .collect();
    let Some(group) = usual(&fewest) else {
        return Ok(false);
    };
    let by = if group.seasons == files {
        ChosenBy::Auto
    } else {
        ChosenBy::Holds
    };
    let now = crate::db::unix_now();
    match choose(pool, tmdb_id, Some(&group.id), by, now).await? {
        Chosen::Done => {
            tracing::info!(
                tmdb_id,
                group = group.name,
                "a series follows a TMDB episode group that fits its files"
            );
            Ok(true)
        }
        Chosen::Busy((season, episode)) => {
            tracing::info!(
                tmdb_id,
                season,
                episode,
                "a series waits to follow the episode group its files fit: a download is on its way"
            );
            Ok(false)
        }
        Chosen::NoSuchGroup | Chosen::EarlierStands => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seasons(counts: &[(i64, i64)]) -> Seasons {
        counts
            .iter()
            .map(|&(s, n)| (s, (1..=n).collect()))
            .collect()
    }

    fn group(id: &str, counts: &[(i64, i64)]) -> Group {
        Group {
            id: id.into(),
            name: id.into(),
            kind: Some(6),
            seasons: seasons(counts),
        }
    }

    #[test]
    fn the_closest_group_holds_most_of_the_files() {
        let files = seasons(&[(1, 24), (2, 22), (3, 12)]);
        let tmdb = seasons(&[(1, 59)]);
        assert!(needs_another(&files, &tmdb));
        assert!(!needs_another(&seasons(&[(1, 30)]), &tmdb));
        let groups = [
            group("a", &[(1, 59)]),
            group("b", &[(1, 24), (2, 23), (3, 12)]),
            group("c", &[(1, 24), (2, 23), (3, 12), (4, 10)]),
            group("d", &[(1, 12), (2, 12)]),
        ];
        // b and c hold all 58; b has fewer beyond them.
        assert_eq!(closest(&files, &tmdb, &groups).unwrap().id, "b");
        let offered = offer(&groups[1], &files);
        assert!(!offered.exact, "one episode of season 2 isn't here");
        assert_eq!(offered.covered, 58);
        // Nothing holds more than TMDB's own order: nothing to suggest.
        assert!(closest(&files, &tmdb, &groups[..1]).is_none());
    }

    #[test]
    fn of_groups_that_fit_alike_the_one_files_are_named_by_is_followed() {
        let of = |id: &str, kind: i64| Group {
            kind: Some(kind),
            ..group(id, &[(1, 24), (2, 23)])
        };
        let (aired, seasons, streamed) = (of("aired", 1), of("seasons", 6), of("streamed", 4));
        let (tvdb, arcs, absolute) = (of("TVDB Order", 1), of("arcs", 5), of("absolute", 2));
        let told = |groups: &[&Group]| usual(groups).map(|g| g.id.clone());
        assert_eq!(told(&[&arcs]).as_deref(), Some("arcs"), "the only one");
        assert_eq!(told(&[&streamed, &aired, &arcs]).as_deref(), Some("aired"));
        assert_eq!(
            told(&[&aired, &tvdb, &seasons]).as_deref(),
            Some("TVDB Order")
        );
        // No telling between two as usual, or among orders files are hardly named by.
        assert_eq!(told(&[&aired, &seasons, &streamed]), None);
        assert_eq!(told(&[&arcs, &absolute]), None);
        assert_eq!(told(&[]), None);
    }
}
