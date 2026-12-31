//! The public trackers Melete reaches itself, and adding one; those that have closed since.

use super::*;

/// A public tracker Melete reaches without Prowlarr.
pub struct Preset {
    /// The name the API adds it by ("thepiratebay", "nyaa"…).
    pub key: &'static str,
    /// The name it's shown and added with.
    pub name: &'static str,
    kind: &'static str,
    url: &'static str,
    categories: &'static [i64],
    movie_params: &'static [&'static str],
    tv_params: &'static [&'static str],
}

/// The public trackers Melete reaches itself, with those that have [`closed`].
pub const PRESETS: [Preset; 6] = [
    Preset {
        key: "thepiratebay",
        name: "The Pirate Bay",
        kind: "apibay",
        url: "https://apibay.org",
        categories: &[
            2000, 2040, 2045, 3000, 3030, 3040, 5000, 5040, 5045, 7020, 7030,
        ],
        // It finds a film by its IMDb id; shows and albums only by name.
        movie_params: &["q", "imdbid"],
        tv_params: &["q"],
    },
    Preset {
        key: "nyaa",
        name: "Nyaa",
        kind: "nyaa",
        url: "https://nyaa.si",
        categories: &[2000, 5070, 7020, 7030],
        movie_params: &[],
        tv_params: &["q"],
    },
    Preset {
        key: "animetosho",
        name: "AnimeTosho",
        kind: "torznab",
        // Closed ([`closed`]): known so that one added before is recognised.
        url: "https://animetosho.org/feed/api",
        categories: &[2020, 5070],
        // Its feed takes plain searches only.
        movie_params: &[],
        tv_params: &["q"],
    },
    Preset {
        key: "uindex",
        name: "Uindex",
        kind: "uindex",
        url: "https://uindex.org",
        categories: &[2000, 5000, 5070],
        // Plain text searches ("Show S01E05") through FlareSolverr.
        movie_params: &[],
        tv_params: &[],
    },
    Preset {
        key: "ebookbay",
        name: "EBookBay",
        kind: "ebookbay",
        url: "https://ebb.la",
        categories: &[3030, 7020, 7030],
        movie_params: &[],
        tv_params: &[],
    },
    Preset {
        key: "internetarchive",
        name: "Internet Archive",
        kind: "archive",
        url: "https://archive.org",
        // Its audiobooks hold every recording twice or more, in several qualities, so they
        // aren't searched.
        categories: &[7020, 7030],
        movie_params: &[],
        tv_params: &[],
    },
];

/// The presets whose tracker has closed: no longer offered, though one added before stays until
/// it's removed. AnimeTosho stopped adding releases in May 2026 and turned its feed off.
const CLOSED: [&str; 1] = ["animetosho"];

/// The name of the preset called `key`, when its tracker has closed.
pub fn closed(key: &str) -> Option<&'static str> {
    PRESETS
        .iter()
        .find(|p| p.key == key && CLOSED.contains(&key))
        .map(|p| p.name)
}

/// The indexers added from a preset whose tracker has closed since, by id.
pub async fn from_closed(pool: &SqlitePool) -> sqlx::Result<Vec<i64>> {
    let urls: Vec<&str> = PRESETS
        .iter()
        .filter(|p| CLOSED.contains(&p.key))
        .map(|p| p.url)
        .collect();
    sqlx::query_scalar(
        "SELECT id FROM indexers
         WHERE source = 'melete' AND url IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::json!(urls).to_string())
    .fetch_all(pool)
    .await
}

/// Why a preset wasn't added.
#[derive(Debug, PartialEq, Eq)]
pub enum NotAdded {
    /// No preset has that key.
    Unknown,
    /// It's behind Cloudflare's check and no FlareSolverr is set.
    NeedsFlareSolverr,
    /// It's there already: its id.
    Already(i64),
}

/// Adds one of [`PRESETS`], turned on; returns its id.
pub async fn add_preset(pool: &SqlitePool, key: &str) -> anyhow::Result<Result<i64, NotAdded>> {
    let Some(preset) = PRESETS.iter().find(|p| p.key == key) else {
        return Ok(Err(NotAdded::Unknown));
    };
    if preset.kind == "uindex" && !torznab::has_flaresolverr() {
        return Ok(Err(NotAdded::NeedsFlareSolverr));
    }
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT id FROM indexers WHERE source = 'melete' AND url = ?")
            .bind(preset.url)
            .fetch_optional(pool)
            .await?;
    if let Some(id) = existing {
        return Ok(Err(NotAdded::Already(id)));
    }
    let id = sqlx::query_scalar(
        "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
             tv_search_params, source, kind, added_at)
         VALUES (?, ?, '', 1, ?, ?, ?, 'melete', ?, ?) RETURNING id",
    )
    .bind(preset.name)
    .bind(preset.url)
    .bind(serde_json::to_string(preset.categories)?)
    .bind(serde_json::to_string(preset.movie_params)?)
    .bind(serde_json::to_string(preset.tv_params)?)
    .bind(preset.kind)
    .bind(unix_now())
    .fetch_one(pool)
    .await?;
    Ok(Ok(id))
}
