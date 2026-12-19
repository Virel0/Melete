//! Music by a sentence with the local AI: the same filters OpenRouter's answer gives
//! (`crate::ai::MusicFilters`), for the apps to run against the library, with nothing sent
//! anywhere. The mix-rules head ([`super::mix`]) reads which of the library's genres fit and
//! whether the listener's favourites are asked for; plain rules in English and French read the
//! rest from the words: genres named as the library names them ([`super::phrase::genres`]),
//! which come before the head's, years ([`super::phrase::years`]), favourites, an order ("most
//! played", "au hasard"), and an artist of the library named in full.
//!
//! An artist is taken only when the name has at least two words ("The Beatles" has), or is the
//! whole sentence, so a one-word name ("Rain") never narrows a sentence that only uses the word. With an artist named,
//! the head's genres are left out: the name says what's wanted better than a guess at its genre.

use crate::ai::{MusicFilters, Ordering};
use crate::search::comparable;

use super::mix::{Asked, History, MOST_GENRES};

/// The words that ask for the listener's favourites, compared as titles are.
const LIKED: &[&str] = &[
    "favourite",
    "favourites",
    "favorite",
    "favorites",
    "liked",
    "loved",
    "starred",
    "songs i love",
    "songs i like",
    "music i love",
    "music i like",
    "tracks i love",
    "tracks i like",
    "favoris",
    "preferes",
    "preferees",
    "coup de coeur",
    "coups de coeur",
    "coup de cœur",
    "coups de cœur",
    "que jaime",
    "que jadore",
];

/// The words that ask for an order, compared as titles are, in the order they're looked for:
/// "recently played" before "recent".
const ORDERS: &[(Ordering, &[&str])] = &[
    (
        Ordering::RecentlyPlayed,
        &[
            "recently played",
            "played recently",
            "played lately",
            "last played",
            "listened to recently",
            "ecoute recemment",
            "ecoutes recemment",
            "ecoutee recemment",
            "ecoutees recemment",
            "derniers ecoutes",
            "dernieres ecoutees",
        ],
    ),
    (
        Ordering::MostPlayed,
        &[
            "most played",
            "played the most",
            "most listened",
            "listened to the most",
            "top played",
            "plus ecoute",
            "plus ecoutes",
            "plus ecoutee",
            "plus ecoutees",
            "plus joues",
        ],
    ),
    (
        Ordering::NewestFirst,
        &[
            "newest",
            "latest",
            "most recent",
            "new releases",
            "recent releases",
            "plus recent",
            "plus recents",
            "plus recentes",
            "nouveautes",
            "dernieres sorties",
            "sorties recentes",
        ],
    ),
    (
        Ordering::Random,
        &[
            "random",
            "randomly",
            "at random",
            "shuffle",
            "shuffled",
            "au hasard",
            "aleatoire",
            "aleatoires",
            "aleatoirement",
        ],
    ),
];

/// The filters for `phrase` over a library whose genres are `genres` (most tracks first) and
/// whose artists are `artists`, with what the head read of it, `asked`; years after
/// `this_year` + 1 aren't believed, as OpenRouter's aren't.
pub fn filters(
    asked: &Asked,
    phrase: &str,
    genres: &[String],
    artists: &[String],
    this_year: i64,
) -> MusicFilters {
    let words = format!(" {} ", comparable(phrase));
    let holds = |wanted: &str| words.contains(&format!(" {wanted} "));
    let search_term = artist(phrase, artists);
    let named = super::phrase::genres(phrase, genres);
    let genres = if !named.is_empty() {
        named
    } else if search_term.is_some() {
        Vec::new()
    } else {
        asked.genres.iter().take(MOST_GENRES).cloned().collect()
    };
    let believed = |year: Option<i64>| year.filter(|y| (1860..=this_year + 1).contains(y));
    let (from, to) = super::phrase::years(phrase);
    let (from_year, to_year) = match (believed(from), believed(to)) {
        (Some(a), Some(b)) => (Some(a.min(b)), Some(a.max(b))),
        other => other,
    };
    MusicFilters {
        search_term,
        genres,
        from_year,
        to_year,
        liked_only: asked.history == Some(History::Favourites) || LIKED.iter().any(|w| holds(w)),
        ordering: ORDERS
            .iter()
            .find(|(_, said)| said.iter().any(|w| holds(w)))
            .map_or(Ordering::ByName, |(ordering, _)| *ordering),
    }
}

/// The artist of `artists` that `phrase` names: the whole phrase, else the longest name of at
/// least two words it holds in full; as the library spells it.
fn artist(phrase: &str, artists: &[String]) -> Option<String> {
    let whole = spelled(phrase);
    let words = format!(" {whole} ");
    let mut best: Option<(usize, &String)> = None;
    for name in artists {
        let compared = spelled(name);
        if compared.is_empty() {
            continue;
        }
        let fits = compared == whole
            || (compared.contains(' ') && words.contains(&format!(" {compared} ")));
        if fits && best.is_none_or(|(length, _)| compared.len() > length) {
            best = Some((compared.len(), name));
        }
    }
    best.map(|(_, name)| name.clone())
}

/// `text` compared as titles are, keeping a leading "the", "a" or "an", which is part of a
/// name ("The Beatles").
fn spelled(text: &str) -> String {
    let compared = comparable(text);
    let first = text.split_whitespace().next().map(str::to_lowercase);
    match first.as_deref() {
        Some(article @ ("the" | "a" | "an")) if !compared.starts_with(&format!("{article} ")) => {
            format!("{article} {compared}")
        }
        _ => compared,
    }
}

#[cfg(test)]
mod tests;
