//! What to write for each person: only what Melete doesn't have yet.

use super::*;

/// One change to Melete's records.
#[derive(Debug, Clone, PartialEq)]
pub enum Write {
    /// The file watched, played this many times, last at this moment.
    Watched {
        file: i64,
        play_count: i64,
        at: i64,
    },
    /// The file stopped this far in.
    Position {
        file: i64,
        seconds: f64,
        duration: Option<f64>,
        at: i64,
    },
    FavouriteMovie(i64),
    FavouriteSeries(i64),
}

/// What comes over for one person.
#[derive(Debug, Default)]
pub struct Person {
    pub jellyfin_name: String,
    pub melete_name: String,
    pub melete_id: i64,
    /// Items found here, by what was done with them.
    pub watched: usize,
    pub started: usize,
    pub favourites: usize,
    /// What Melete doesn't have yet, to write.
    pub writes: Vec<Write>,
    /// What wasn't found here, as the report names it.
    pub not_found: Vec<String>,
    /// Favourite episodes, which Melete has no place for.
    pub favourite_episodes: usize,
}

/// What the import does, person by person.
#[derive(Debug, Default)]
pub struct Plan {
    pub people: Vec<Person>,
}

/// The Melete user each Jellyfin user is mapped to, in the server's order, after checking
/// that every user on the server is mapped or skipped and every mapping names one.
///
/// # Errors
///
/// Lists the users neither mapped nor skipped, ids mapped or skipped that the server doesn't
/// have, and Melete names that aren't users.
pub async fn mapped(
    melete: &SqlitePool,
    request: &Request,
    on_server: &[(String, String)],
) -> anyhow::Result<Vec<(String, String, String, i64)>> {
    let known: HashSet<&str> = on_server.iter().map(|(id, _)| id.as_str()).collect();
    let mut problems = Vec::new();
    for (id, name) in on_server {
        if !request.users.contains_key(id) && !request.skipped.contains(id) {
            problems.push(format!(
                "  {id}  {name}: map it with --user {id}=<name>, or leave it out with --skip-user {id}"
            ));
        }
    }
    let mut asked: Vec<&String> = request.users.keys().chain(&request.skipped).collect();
    asked.sort();
    for id in asked {
        if !known.contains(id.as_str()) {
            problems.push(format!("  {id}: no such user on the Jellyfin server"));
        }
    }
    let mut people = Vec::new();
    for (id, jellyfin_name) in on_server {
        let Some(name) = request.users.get(id) else {
            continue;
        };
        let found: Option<(i64, String)> =
            sqlx::query_as("SELECT id, username FROM users WHERE username = ?")
                .bind(name)
                .fetch_optional(melete)
                .await?;
        match found {
            Some((melete_id, username)) => {
                people.push((id.clone(), jellyfin_name.clone(), username, melete_id));
            }
            None => problems.push(format!(
                "  {name}: no such Melete user (create it first with melete user add {name})"
            )),
        }
    }
    if !problems.is_empty() {
        bail!(
            "every Jellyfin user must be mapped to a Melete user or skipped:\n{}",
            problems.join("\n")
        );
    }
    Ok(people)
}

/// What Melete has for one file and person.
#[derive(Debug, Clone, Copy, Default, sqlx::FromRow)]
struct Stored {
    position_seconds: f64,
    watched: bool,
    play_count: i64,
}

async fn stored(pool: &SqlitePool, user: i64, file: i64) -> sqlx::Result<Stored> {
    Ok(sqlx::query_as(
        "SELECT position_seconds, watched, play_count FROM playback_progress
         WHERE user_id = ? AND file_id = ?",
    )
    .bind(user)
    .bind(file)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

/// The present movies or series matched to `tmdb`.
async fn titles(pool: &SqlitePool, table: Kind, tmdb: i64) -> sqlx::Result<Vec<i64>> {
    let sql = match table {
        Kind::Movie => {
            "SELECT id FROM movies WHERE match_status = 'matched' AND match_tmdb_id = ?
             AND missing_since IS NULL ORDER BY id"
        }
        _ => {
            "SELECT id FROM series WHERE match_status = 'matched' AND match_tmdb_id = ?
             AND missing_since IS NULL ORDER BY id"
        }
    };
    sqlx::query_scalar(sql).bind(tmdb).fetch_all(pool).await
}

/// The present files an item stands for: a movie's every file; an episode's file, or the
/// multi-episode file holding it.
async fn files(pool: &SqlitePool, item: &Item, titles: &[i64]) -> sqlx::Result<Vec<i64>> {
    let mut found = Vec::new();
    for title in titles {
        let mut ids: Vec<i64> = if item.kind == Kind::Movie {
            sqlx::query_scalar(
                "SELECT id FROM media_files WHERE movie_id = ? AND missing_since IS NULL
                 ORDER BY id",
            )
            .bind(title)
            .fetch_all(pool)
            .await?
        } else {
            sqlx::query_scalar(
                "SELECT id FROM media_files WHERE series_id = ? AND season = ?
                 AND ? BETWEEN episode AND COALESCE(episode_end, episode)
                 AND missing_since IS NULL ORDER BY id",
            )
            .bind(title)
            .bind(item.season)
            .bind(item.episode)
            .fetch_all(pool)
            .await?
        };
        found.append(&mut ids);
    }
    Ok(found)
}

/// How the report names an item.
fn named(item: &Item, series: &HashMap<String, Item>) -> String {
    match item.kind {
        Kind::Episode => {
            let show = item
                .series
                .as_ref()
                .and_then(|id| series.get(id))
                .map_or("an unknown series", |s| s.name.as_str());
            match (item.season, item.episode) {
                (Some(s), Some(e)) => format!("{show} S{s:02}E{e:02}"),
                _ => format!("{show}: {}", item.name),
            }
        }
        _ => match item.year {
            Some(year) => format!("{} ({year})", item.name),
            None => item.name.clone(),
        },
    }
}

/// What to write for each present file a watched or started `item` stands for, among `titles`,
/// for Melete user `user`, counting the item; false when it has no file here.
async fn file_writes(
    melete: &SqlitePool,
    user: i64,
    item: &Item,
    titles: &[i64],
    at: i64,
    person: &mut Person,
) -> sqlx::Result<bool> {
    let files = files(melete, item, titles).await?;
    if files.is_empty() {
        return Ok(false);
    }
    if item.played {
        person.watched += 1;
    } else {
        person.started += 1;
    }
    let play_count = item.play_count.max(1);
    for file in files {
        let has = stored(melete, user, file).await?;
        if item.played {
            if !has.watched || has.play_count < play_count {
                person.writes.push(Write::Watched {
                    file,
                    play_count,
                    at,
                });
            }
        } else if !has.watched && has.position_seconds < item.position_seconds {
            person.writes.push(Write::Position {
                file,
                seconds: item.position_seconds,
                duration: item.runtime_seconds,
                at,
            });
        }
    }
    Ok(true)
}

/// What to write for `items`, one person's, for Melete user `user`: only what Melete doesn't
/// have yet.
///
/// # Errors
///
/// When Melete's database can't be read.
pub async fn plan_person(melete: &SqlitePool, user: i64, items: &[Item]) -> anyhow::Result<Person> {
    let series: HashMap<String, Item> = items
        .iter()
        .filter(|i| i.kind == Kind::Series)
        .map(|i| (i.id.clone(), i.clone()))
        .collect();
    let mut person = Person {
        melete_id: user,
        ..Person::default()
    };
    let now = unix_now();
    let mut favourites: BTreeSet<(bool, i64)> = BTreeSet::new();
    for item in items.iter().filter(|i| i.done_with()) {
        let tmdb = match item.kind {
            Kind::Episode => item
                .series
                .as_ref()
                .and_then(|id| series.get(id))
                .and_then(|s| s.tmdb),
            _ => item.tmdb,
        };
        let not_found = |why: &str| format!("{}: {why}", named(item, &series));
        let Some(tmdb) = tmdb else {
            person
                .not_found
                .push(not_found("no TMDB id on the Jellyfin server"));
            continue;
        };
        let table = if item.kind == Kind::Movie {
            Kind::Movie
        } else {
            Kind::Series
        };
        let here = titles(melete, table, tmdb).await?;
        if here.is_empty() {
            person
                .not_found
                .push(not_found(&format!("TMDB {tmdb} isn't in the library")));
            continue;
        }
        if item.favourite {
            match item.kind {
                Kind::Episode => person.favourite_episodes += 1,
                kind => {
                    person.favourites += 1;
                    for title in &here {
                        favourites.insert((kind == Kind::Series, *title));
                    }
                }
            }
        }
        if item.kind == Kind::Series || !(item.played || item.position_seconds > 0.0) {
            continue;
        }
        let at = item.last_played.unwrap_or(now);
        if !file_writes(melete, user, item, &here, at, &mut person).await? {
            person
                .not_found
                .push(not_found("no file of it in the library"));
        }
    }
    for (is_series, title) in favourites {
        let column = if is_series { "series_id" } else { "movie_id" };
        let has: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM favourites WHERE user_id = ? AND {column} = ?"
        )))
        .bind(user)
        .bind(title)
        .fetch_optional(melete)
        .await?;
        if has.is_none() {
            person.writes.push(if is_series {
                Write::FavouriteSeries(title)
            } else {
                Write::FavouriteMovie(title)
            });
        }
    }
    Ok(person)
}
