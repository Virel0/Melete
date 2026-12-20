//! What a search is for: a wanted movie, season or episode, loaded with what's known of it, and
//! every monitored one.

use super::*;

#[derive(sqlx::FromRow)]
pub(super) struct WantedRow {
    pub(super) title: String,
    pub(super) year: Option<i64>,
    pub(super) imdb_id: Option<String>,
    pub(super) tmdb_id: Option<i64>,
    pub(super) tvdb_id: Option<i64>,
    pub(super) original_language: Option<String>,
    pub(super) quality_profile: Option<String>,
    pub(super) profile_id: Option<i64>,
    pub(super) movie_id: Option<i64>,
    pub(super) series_id: Option<i64>,
    /// TMDB's original title, when the title is in its cache.
    pub(super) original_title: Option<String>,
    /// A series Sonarr or the admin calls anime; read only where a search needs it.
    #[sqlx(default)]
    pub(super) anime: bool,
    /// A series' own audio choice and its limit; read only for series.
    #[sqlx(default)]
    pub(super) audio_language: Option<String>,
    #[sqlx(default)]
    pub(super) lowest_resolution: Option<i64>,
    /// An anime series with its own audio choice; read only for series.
    #[sqlx(default)]
    pub(super) dual_first: bool,
}

pub(crate) async fn load_wanted(
    pool: &SqlitePool,
    target: Target,
) -> anyhow::Result<Option<Wanted>> {
    let (query, id) = match target {
        Target::Movie(id) => (
            "SELECT w.title, w.year, w.imdb_id, w.tmdb_id, NULL AS tvdb_id, w.original_language,
                    w.quality_profile, w.profile_id, w.movie_id, NULL AS series_id, t.original_title
             FROM wanted_movies w LEFT JOIN tmdb_movies t ON t.tmdb_id = w.tmdb_id
             WHERE w.id = ?",
            id,
        ),
        Target::Series { id, .. } => (
            "SELECT w.title, w.year, NULL AS imdb_id, w.tmdb_id, w.tvdb_id, w.original_language,
                    w.quality_profile, w.profile_id, NULL AS movie_id, w.series_id, t.original_name AS original_title,
                    w.series_type = 'anime' AS anime, w.audio_language, w.lowest_resolution,
                    w.series_type = 'anime' AND w.audio_language IS NOT NULL AS dual_first
             FROM wanted_series w LEFT JOIN tmdb_series t ON t.tmdb_id = w.tmdb_id
             WHERE w.id = ?",
            id,
        ),
    };
    let row: Option<WantedRow> = sqlx::query_as(query).bind(id).fetch_optional(pool).await?;
    Ok(row.map(wanted_from))
}

pub(super) fn wanted_from(row: WantedRow) -> Wanted {
    Wanted {
        titles: std::iter::once(row.title)
            .chain(row.original_title)
            .collect(),
        year: row.year,
        imdb_id: row.imdb_id,
        tmdb_id: row.tmdb_id,
        tvdb_id: row.tvdb_id,
        original_language: row.original_language,
        profile: row.quality_profile,
        profile_id: row.profile_id,
        movie_id: row.movie_id,
        series_id: row.series_id,
        anime: row.anime,
        audio: row.audio_language.map(|language| AudioChoice {
            language,
            lowest: row.lowest_resolution,
        }),
        dual_first: row.dual_first,
    }
}

/// A wanted movie or series, by its id in the wanted list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Title {
    Movie(i64),
    Series(i64),
}

#[derive(sqlx::FromRow)]
pub(super) struct WantedIdRow {
    pub(super) id: i64,
    #[sqlx(flatten)]
    pub(super) row: WantedRow,
}

/// Every monitored wanted title, for checking releases nobody searched for.
pub(crate) async fn monitored_wanted(pool: &SqlitePool) -> anyhow::Result<Vec<(Title, Wanted)>> {
    let movies: Vec<WantedIdRow> = sqlx::query_as(
        "SELECT w.id, w.title, w.year, w.imdb_id, w.tmdb_id, NULL AS tvdb_id, w.original_language,
                w.quality_profile, w.profile_id, w.movie_id, NULL AS series_id, t.original_title
         FROM wanted_movies w LEFT JOIN tmdb_movies t ON t.tmdb_id = w.tmdb_id
         WHERE w.monitored = 1 ORDER BY w.id",
    )
    .fetch_all(pool)
    .await?;
    let series: Vec<WantedIdRow> = sqlx::query_as(
        "SELECT w.id, w.title, w.year, NULL AS imdb_id, w.tmdb_id, w.tvdb_id, w.original_language,
                w.quality_profile, w.profile_id, NULL AS movie_id, w.series_id, t.original_name AS original_title,
                w.audio_language, w.lowest_resolution,
                w.series_type = 'anime' AND w.audio_language IS NOT NULL AS dual_first
         FROM wanted_series w LEFT JOIN tmdb_series t ON t.tmdb_id = w.tmdb_id
         WHERE w.monitored = 1 ORDER BY w.id",
    )
    .fetch_all(pool)
    .await?;
    Ok(movies
        .into_iter()
        .map(|r| (Title::Movie(r.id), wanted_from(r.row)))
        .chain(
            series
                .into_iter()
                .map(|r| (Title::Series(r.id), wanted_from(r.row))),
        )
        .collect())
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
        return Ok(Ok(with_audio(profile, wanted)));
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
    .map(|profile| with_audio(profile, wanted))
    .ok_or_else(|| {
        Refused::NoProfile(format!(
            "the quality profile {profile_name:?} isn't imported; import {}'s profiles first",
            app.name()
        ))
    }))
}

/// `profile` with the show's own audio choice, when it has one: its language used over the
/// profile's.
fn with_audio(mut profile: Loaded, wanted: &Wanted) -> Loaded {
    if let Some(audio) = &wanted.audio {
        profile.profile.language = Some(audio.language.clone());
        profile.audio = Some(audio.clone());
    }
    profile
}

/// A dual-audio release counts as English too, beside the original language its name implies,
/// for a show whose own audio choice is English: such releases pair the original with an
/// English dub. Its files are checked once imported ([`crate::upgrades::check_audio`]).
pub(crate) fn dual_audio_counts(wanted: &Wanted, release: &Release, facts: &mut Facts) {
    let english = wanted.audio.as_ref().is_some_and(|a| a.language == "en");
    if english && release.dual_audio && !facts.languages.iter().any(|l| l == "en") {
        facts.languages.push("en".into());
    }
}
