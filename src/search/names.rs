//! A release that gives several names, "Title | Other title - S01E05". It's the wanted title when
//! every one of them is known as the title's: a name nobody knows may be a later season's, a
//! sequel's, or the other film on the disc. TMDB is asked what the title is also called.

use super::*;

/// The names a release's title gives, as they're compared: the whole title, then each name in
/// "Title | Other title" (a `|` with a space on both sides). A name repeating the release's own
/// year ("Title (2020) | Other title (2020)") is that name without it.
pub(crate) fn names(release: &Release) -> Vec<String> {
    let whole = comparable(&release.title);
    if whole.is_empty() {
        return Vec::new();
    }
    let parts: Vec<&str> = release.title.split(" | ").collect();
    let several = parts.len() > 1;
    std::iter::once(whole)
        .chain(
            parts
                .into_iter()
                .filter(|_| several)
                .map(|part| comparable(own_year_off(part, release.year)))
                .filter(|name| !name.is_empty()),
        )
        .collect()
}

fn own_year_off(name: &str, year: Option<i64>) -> &str {
    let same = year.is_some_and(|year| name.trim_end().ends_with(&format!("({year})")));
    if same { without_year(name) } else { name }
}

/// Titles, as they're compared.
fn compared(titles: &[String]) -> Vec<String> {
    titles
        .iter()
        .map(|t| comparable(without_year(t)))
        .filter(|t| !t.is_empty())
        .collect()
}

/// How a release's names fit a title.
#[derive(Debug, PartialEq, Eq)]
enum Fit {
    /// The whole of it is one of the title's names, or each of its names is.
    All,
    /// Only some of its names are.
    Some,
    None,
}

fn fit(release: &Release, wanted: &Wanted) -> Fit {
    let titles = compared(&wanted.titles);
    let names = names(release);
    let Some((whole, each)) = names.split_first() else {
        return Fit::None;
    };
    let known = each.iter().filter(|name| titles.contains(name)).count();
    if titles.contains(whole) || (known > 0 && known == each.len()) {
        Fit::All
    } else if known > 0 {
        Fit::Some
    } else {
        Fit::None
    }
}

/// Why a release isn't the wanted title by its names.
pub(super) fn not_named(release: &Release, wanted: &Wanted) -> Option<String> {
    match fit(release, wanted) {
        Fit::All => None,
        Fit::Some => Some(format!(
            "it's {:?}, and not all of those are known names of the title",
            release.title
        )),
        Fit::None => Some(format!(
            "it's {:?}, not {:?}",
            release.title,
            wanted
                .titles
                .first()
                .map(String::as_str)
                .unwrap_or_default()
        )),
    }
}

/// The wanted title with what TMDB says it's also called, for a release only some of whose names
/// are known; `None` when that isn't in question, or TMDB can't say.
pub(super) async fn also_called(
    pool: &SqlitePool,
    tmdb: Option<&crate::tmdb::Client>,
    wanted: &Wanted,
    target: Target,
    release: &Release,
    looked: &mut Looked,
) -> anyhow::Result<Option<Wanted>> {
    let Some(tmdb) = tmdb.filter(|_| fit(release, wanted) == Fit::Some) else {
        return Ok(None);
    };
    let tv = matches!(target, Target::Series { .. });
    // TMDB's entry by its id, or by the TVDB id when Sonarr didn't know the TMDB one.
    let id: Option<i64> = match wanted.tmdb_id {
        None if tv => {
            sqlx::query_scalar(
                "SELECT tmdb_id FROM tmdb_series WHERE tvdb_id = ? ORDER BY tmdb_id LIMIT 1",
            )
            .bind(wanted.tvdb_id)
            .fetch_optional(pool)
            .await?
        }
        id => id,
    };
    let Some(id) = id else { return Ok(None) };
    if tv && counts_from_one(&release.episodes) && !one_season(pool, id).await? {
        return Ok(None);
    }
    if looked.other_names.is_none() {
        let said = tmdb.other_titles(tv, id).await.unwrap_or_else(|err| {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't ask TMDB what a title is also called"
            );
            None
        });
        looked.other_names = Some(whole_title_only(&wanted.titles, said.unwrap_or_default()));
    }
    let others = looked.other_names.iter().flatten().cloned();
    Ok(Some(Wanted {
        titles: wanted.titles.iter().cloned().chain(others).collect(),
        ..wanted.clone()
    }))
}

/// Whether a release's numbers may be a later season's own, which start at 1 again when it goes by
/// its own name ("Nisemonogatari - 05", "Nisemonogatari S01E05"). TMDB lists such names with the
/// show's, and nothing in them says which they are.
fn counts_from_one(episodes: &Episodes) -> bool {
    match episodes {
        Episodes::Standard { season, .. } | Episodes::SeasonPart { season, .. } => *season <= 1,
        Episodes::Seasons(seasons) => seasons.as_slice() == [1],
        _ => true,
    }
}

/// Whether TMDB lists the show with one season, specials aside, in its own order and in the one
/// followed. Not when its episodes aren't known.
async fn one_season(pool: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    let seasons: i64 = sqlx::query_scalar(
        "SELECT max((SELECT count(DISTINCT season) FROM tmdb_episodes
                     WHERE series_tmdb_id = ?1 AND season > 0),
                    (SELECT count(DISTINCT season) FROM episodes_in_order
                     WHERE series_tmdb_id = ?1 AND season > 0))",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    Ok(seasons == 1)
}

/// Of the names TMDB lists, those for the whole title: it lists seasons' and arcs' names too. Left
/// out are any that hold another name ("Title Second Arc" or "New Title" beside "Title"), or say or
/// end in a number or a word for a part that the title's own names don't end in.
fn whole_title_only(own: &[String], mut listed: Vec<String>) -> Vec<String> {
    let own = compared(own);
    let squeezed = |name: &str| name.replace(' ', "");
    let mut names = own.clone();
    listed.sort_by_key(|title| squeezed(&comparable(without_year(title))).len());
    listed.retain(|title| {
        let name = comparable(without_year(title));
        let holds = |known: &String| {
            squeezed(&name).starts_with(&squeezed(known))
                || format!(" {name} ").contains(&format!(" {known} "))
        };
        let keep = !name.is_empty() && !names.iter().any(holds) && !names_a_part(&name, &own);
        if keep {
            names.push(name);
        }
        keep
    });
    listed
}

/// Whether a compared name says it's a part of something: "show season 2", "show second arc",
/// "show iii". A number the title's own names end in too ("mob psycho 100") doesn't.
fn names_a_part(name: &str, own: &[String]) -> bool {
    const PARTS: [&str; 12] = [
        "season",
        "seasons",
        "cour",
        "part",
        "arc",
        "hen",
        "chapter",
        "saison",
        "temporada",
        "staffel",
        "stagione",
        "ova",
    ];
    name.split(' ').any(|word| PARTS.contains(&word))
        || number_ending(name)
            .is_some_and(|number| !own.iter().any(|title| number_ending(title) == Some(number)))
}

/// The number a compared name ends in, after something else: a word ("iii", "two") or figures,
/// even joined to one ("s3", "オーバーロードⅲ"). A name that's all figures ("1917") has none.
fn number_ending(name: &str) -> Option<&str> {
    const NUMBERS: [&str; 18] = [
        "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "two", "three", "four", "five",
        "six", "seven", "eight", "nine", "ten",
    ];
    if let Some((_, last)) = name.rsplit_once(' ')
        && NUMBERS.contains(&last)
    {
        return Some(last);
    }
    let before = name.trim_end_matches(char::is_numeric);
    let figures = &name[before.len()..];
    (!figures.is_empty() && !before.is_empty()).then_some(figures)
}

#[cfg(test)]
mod tests;
