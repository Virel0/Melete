//! Files named in another episode numbering than the order their show follows ("S02E01" under an
//! order whose one season holds every episode): which episode each one is gets worked out, never
//! guessed, and the file counts as that episode in the order followed. Nothing on disk is renamed.
//!
//! In order of trust: the episode title after the name's season and episode, when it's all of
//! one of TMDB's titles for the show ("the", "a" and "an" left out of both), followed by
//! nothing but release tags ("WEBDL-1080p")
//! (placeholders such as "Episode 5", titles shorter than two words or eight letters, and titles
//! within the show's own name don't count); otherwise the name's season and episode in another
//! numbering that every such file of the show fits, and that numbers every file named in the
//! order followed as the same episode: TMDB's own when it does, else the one episode group that
//! does. A file none of these places stays as its name says, not in the order. Files numbered
//! from the first episode are left to [`super::absolute`].
//!
//! A title says which episode a file is over its numbers, whichever numbering they're in: a file
//! named "S02E36 - <the title of another episode>" is that other episode, or in no episode of the
//! order when the order leaves that one out, never the episode its numbers would make it
//! ([`by_its_title`], [`told_by_title`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use sqlx::SqliteConnection;

use super::absolute::Placed;
use super::parse::EpisodeNumber;

/// TMDB's names for episodes it has no title for, in the languages metadata comes in.
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(episode|ep|folge|episodio|épisode|epizod|aflevering|capitulo|capítulo|odcinek|серия|エピソード|第)\s*\d+(\s*(話|화|회))?$")
        .expect("the pattern is valid")
});

/// A name's season and episode ("S05E10", "S05E10-E11", "5x10"); its title comes after.
static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bS\d{1,4}\s*E\d{1,4}(?:-?E\d{1,4})*\b|\b\d{1,2}x\d{2,4}\b")
        .expect("the pattern is valid")
});

/// Words that end a title in a release-style name, besides any with a digit ("1080p", "x265").
const RELEASE_WORDS: &[&str] = &[
    "web",
    "webdl",
    "webrip",
    "dl",
    "bluray",
    "bdrip",
    "brrip",
    "hdtv",
    "dvd",
    "dvdrip",
    "remux",
    "proper",
    "repack",
    "hevc",
    "avc",
    "aac",
    "flac",
    "opus",
    "dts",
    "dual",
    "multi",
    "audio",
    "sub",
    "subs",
    "subbed",
    "dub",
    "dubbed",
    "eng",
    "jpn",
    "uncensored",
    "internal",
    "hdr",
    "sdr",
    "dovi",
    "remastered",
    "mkv",
];

/// What a show's files named in another numbering can be recognised by.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// Its episodes' titles.
    titles: Titles,
    /// The other numbering its stray names all fit: season and episode to TMDB id; empty when
    /// none does, or no telling which.
    numbering: HashMap<(i64, i64), i64>,
    /// Each TMDB episode's season and episode in the order followed.
    in_order: HashMap<i64, (i64, i64)>,
}

/// Lower case, letters and digits only, as words.
fn word_list(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether a title ([`word_list`]) says enough to tell its episode by: two words or more, or one
/// of eight letters, and not a placeholder.
fn telling(title: &[String]) -> bool {
    let long = title.len() > 1 || title.first().is_some_and(|w| w.chars().count() >= 8);
    long && !PLACEHOLDER.is_match(&title.join(" "))
}

/// The words of the title a name gives after its season and episode, numbers from the first
/// episode before it left out; empty when it gives none.
fn title_words(stem: &str) -> Vec<String> {
    // Underscores for spaces ("Show_-_S02E36_-_Title"): the marker's word boundaries need spaces.
    let stem = stem.replace('_', " ");
    let Some(marker) = MARKER.find(&stem) else {
        return Vec::new();
    };
    let words = word_list(&stem[marker.end()..]);
    let numbers = words
        .iter()
        .take_while(|w| w.chars().all(|c| c.is_ascii_digit()))
        .count();
    words[numbers..].to_vec()
}

/// Whether a name (`stem`) gives words after its season and episode that could be a title.
pub(crate) fn gives_title(stem: &str) -> bool {
    !title_words(stem).is_empty()
}

/// Words a release's title and TMDB's can differ by and still be the same title ("The Power of
/// the Uchiha", "The Power of Uchiha").
const ARTICLES: &[&str] = &["the", "a", "an"];

/// `list` without its [`ARTICLES`].
fn without_articles(list: &[String]) -> Vec<&String> {
    list.iter()
        .filter(|w| !ARTICLES.contains(&w.as_str()))
        .collect()
}

/// Whether `rest` starts with `title`, followed by nothing or a release tag, [`ARTICLES`] left
/// out of both.
fn titled(rest: &[String], title: &[String]) -> bool {
    let (rest, title) = (without_articles(rest), without_articles(title));
    !title.is_empty()
        && rest.starts_with(&title)
        && rest.get(title.len()).is_none_or(|next| {
            next.chars().any(|c| c.is_ascii_digit()) || RELEASE_WORDS.contains(&next.as_str())
        })
}

/// A show's episode titles that tell an episode ([`telling`], not within the show's own name), as
/// [`word_list`]s, with their TMDB ids.
pub(crate) type Titles = Vec<(Vec<String>, i64)>;

/// Show `show`'s [`Titles`].
pub(crate) async fn titles(conn: &mut SqliteConnection, show: i64) -> sqlx::Result<Titles> {
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM tmdb_series WHERE tmdb_id = ?")
        .bind(show)
        .fetch_optional(&mut *conn)
        .await?;
    let own_name = format!(" {} ", word_list(&name.unwrap_or_default()).join(" "));
    let episodes: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT tmdb_id, name FROM tmdb_episodes WHERE series_tmdb_id = ?")
            .bind(show)
            .fetch_all(&mut *conn)
            .await?;
    Ok(episodes
        .iter()
        .filter_map(|(id, title)| {
            let title = word_list(title.as_deref()?);
            let within_name = own_name.contains(&format!(" {} ", title.join(" ")));
            (telling(&title) && !within_name).then_some((title, *id))
        })
        .collect())
}

/// What show `show`'s files can be recognised by, given its stray names (season, first and last
/// episode: names that are no episode of the order followed; none when only titles are asked).
pub(crate) async fn known(
    conn: &mut SqliteConnection,
    show: i64,
    strays: &[(i64, i64, i64)],
) -> sqlx::Result<Known> {
    let titles = titles(&mut *conn, show).await?;
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT tmdb_id, season, episode FROM episodes_in_order WHERE series_tmdb_id = ?",
    )
    .bind(show)
    .fetch_all(&mut *conn)
    .await?;
    let in_order: HashMap<i64, (i64, i64)> = rows.iter().map(|&(id, s, e)| (id, (s, e))).collect();
    let numbering = if strays.is_empty() {
        HashMap::new()
    } else {
        numbering(&mut *conn, show, strays, &rows).await?
    };
    Ok(Known {
        titles,
        numbering,
        in_order,
    })
}

/// The other numbering show `show`'s stray names all fit (see [`Known`]), given its episodes in
/// the order followed (`rows`: TMDB id, season, episode).
async fn numbering(
    conn: &mut SqliteConnection,
    show: i64,
    strays: &[(i64, i64, i64)],
    rows: &[(i64, i64, i64)],
) -> sqlx::Result<HashMap<(i64, i64), i64>> {
    let by_place: HashMap<(i64, i64), i64> = rows.iter().map(|&(id, s, e)| ((s, e), id)).collect();
    // The names that are episodes of the order: another numbering must make each the same one.
    let named: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT DISTINCT f.season, f.episode FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE s.match_tmdb_id = ? AND s.missing_since IS NULL AND f.missing_since IS NULL
           AND f.season > 0 AND f.mapped = 0 AND f.absolute_episode IS NULL",
    )
    .bind(show)
    .fetch_all(&mut *conn)
    .await?;
    let named: Vec<((i64, i64), i64)> = named
        .into_iter()
        .filter_map(|place| Some((place, *by_place.get(&place)?)))
        .collect();
    let fits = |numbering: &HashMap<(i64, i64), i64>| {
        !strays.is_empty()
            && strays
                .iter()
                .all(|&(s, first, last)| (first..=last).all(|e| numbering.contains_key(&(s, e))))
            && named
                .iter()
                .all(|(place, id)| numbering.get(place) == Some(id))
    };
    let followed: Option<Option<String>> =
        sqlx::query_scalar("SELECT group_id FROM series_orders WHERE series_tmdb_id = ?")
            .bind(show)
            .fetch_optional(&mut *conn)
            .await?;
    let followed = followed.flatten();
    // TMDB's own, unless it's the order followed (whose numbers the strays aren't).
    let own: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT season, episode, tmdb_id FROM tmdb_episodes
         WHERE series_tmdb_id = ? AND season > 0",
    )
    .bind(show)
    .fetch_all(&mut *conn)
    .await?;
    let own: HashMap<(i64, i64), i64> = own.into_iter().map(|(s, e, id)| ((s, e), id)).collect();
    Ok(if followed.is_some() && fits(&own) {
        own
    } else {
        let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
            "SELECT ge.group_id, ge.season, ge.episode, ge.episode_tmdb_id
             FROM tmdb_episode_group_episodes ge
             JOIN tmdb_episode_groups g ON g.id = ge.group_id
             WHERE g.series_tmdb_id = ? AND g.fetched_at IS NOT NULL AND ge.season > 0
               AND g.id IS NOT ?",
        )
        .bind(show)
        .bind(&followed)
        .fetch_all(&mut *conn)
        .await?;
        let mut groups: HashMap<String, HashMap<(i64, i64), i64>> = HashMap::new();
        for (group, s, e, id) in rows {
            groups.entry(group).or_default().insert((s, e), id);
        }
        let mut fitting = groups.into_values().filter(|g| fits(g));
        match (fitting.next(), fitting.next()) {
            (Some(one), None) => one,
            _ => HashMap::new(),
        }
    })
}

/// The one episode whose title is the one `stem` gives ([`title_words`], [`titled`]); None for
/// none, or two.
fn by_title(titles: &[(Vec<String>, i64)], stem: &str) -> Option<i64> {
    let given = title_words(stem);
    let mut found = titles
        .iter()
        .filter(|(title, _)| titled(&given, title))
        .map(|(_, id)| *id);
    let id = found.next()?;
    found.all(|other| other == id).then_some(id)
}

/// The one TMDB episode a file's name (`rel_path`) gives the title of ([`by_title`]), for a name
/// of one episode; None when it gives no title, or none that tells one episode.
pub(crate) fn told_by_title(titles: &Titles, rel_path: &str) -> Option<i64> {
    let (named, _) = super::absolute::named(rel_path);
    named.filter(|n| n.episode_end.is_none())?;
    by_title(titles, super::scan::stem(rel_path))
}

/// Of `files` (ids), those numbered as an episode whose names give another episode's title
/// ([`told_by_title`]): never picked to play as that episode (next up, continue watching), even
/// before the next numbering run places them where their titles say.
pub(crate) async fn misnumbered(
    conn: &mut SqliteConnection,
    files: &[i64],
) -> sqlx::Result<HashSet<i64>> {
    let ids = serde_json::to_string(files).expect("a list of numbers is JSON");
    let rows: Vec<(i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT f.id, f.rel_path, s.match_tmdb_id,
             (SELECT e.tmdb_id FROM episodes_in_order e
              WHERE e.series_tmdb_id = s.match_tmdb_id AND e.season = f.season
                AND e.episode = f.episode)
         FROM json_each(?) j
         JOIN media_files f ON f.id = j.value
         JOIN series s ON s.id = f.series_id
         WHERE f.season IS NOT NULL AND f.episode_end IS NULL AND s.match_tmdb_id IS NOT NULL",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut shows: HashMap<i64, Titles> = HashMap::new();
    let mut out = HashSet::new();
    for (id, rel_path, show, episode) in rows {
        // Most names give no title: no titles to read for them.
        if !gives_title(super::scan::stem(&rel_path)) {
            continue;
        }
        let titles = match shows.entry(show) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(titles(&mut *conn, show).await?),
        };
        if told_by_title(titles, &rel_path).is_some_and(|told| Some(told) != episode) {
            out.insert(id);
        }
    }
    Ok(out)
}

/// Where the one episode a file's name (`stem`, giving `named`) gives the title of is in the
/// order followed: Some(None) when the order leaves it out; None when the name gives no title
/// that tells one episode, or names several episodes.
pub(crate) fn by_its_title(
    known: &Known,
    stem: &str,
    named: &EpisodeNumber,
) -> Option<Option<(i64, i64)>> {
    if named.episode_end.is_some() {
        return None;
    }
    let id = by_title(&known.titles, stem)?;
    Some(known.in_order.get(&id).copied())
}

/// Where a file whose name (`stem`, giving `named`) is no episode of the order followed goes in
/// it, recognised by what `known` has; None when it can't be told.
pub(crate) fn recognise(known: &Known, stem: &str, named: &EpisodeNumber) -> Option<Placed> {
    if let Some(place) = by_its_title(known, stem, named) {
        // Its title says which; one the order leaves out has no place in it.
        let (season, episode) = place?;
        return Some((season, episode, None, true));
    }
    let in_order = |episode: i64| {
        known
            .numbering
            .get(&(named.season, episode))
            .and_then(|id| known.in_order.get(id))
            .copied()
    };
    let (season, first) = in_order(named.episode)?;
    let Some(end) = named.episode_end else {
        return Some((season, first, None, true));
    };
    // Several episodes: still one run of them, in one season, in the order followed.
    let (end_season, last) = in_order(end)?;
    (end_season == season && last - first == end - named.episode).then_some((
        season,
        first,
        Some(last),
        true,
    ))
}

/// Files recognised for a show their folder is no longer matched to go back to what their names
/// say: what they were recognised as was that show's episode. How many.
pub(crate) async fn forget_unmatched(conn: &mut SqliteConnection) -> sqlx::Result<usize> {
    let files: Vec<(i64, String)> = sqlx::query_as(
        "SELECT f.id, f.rel_path FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE f.mapped = 1 AND f.absolute_episode IS NULL AND s.match_tmdb_id IS NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (id, rel_path) in &files {
        let named = super::absolute::named(rel_path).0;
        sqlx::query(
            "UPDATE media_files SET season = ?, episode = ?, episode_end = ?, mapped = 0
             WHERE id = ?",
        )
        .bind(named.as_ref().map(|n| n.season))
        .bind(named.as_ref().map(|n| n.episode))
        .bind(named.as_ref().and_then(|n| n.episode_end))
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(files.len())
}

#[cfg(test)]
mod tests;
