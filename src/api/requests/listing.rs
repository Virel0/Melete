//! Searching for something to ask for, listing requests, and following one's own newest requests as
//! events.

use super::*;

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    pub(super) kind: String,
    pub(super) q: String,
    /// Narrows an album or song search.
    pub(super) artist: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct SoulseekQuery {
    pub(super) q: String,
}

/// Songs on Soulseek for music MusicBrainz doesn't know (admins only): only the words go to
/// slskd.
pub(super) async fn soulseek(
    State(state): State<RequestState>,
    Query(query): Query<SoulseekQuery>,
) -> Result<Json<Vec<request_search::Heard>>, ApiError> {
    request_search::search_soulseek(state.sources.slskd.as_deref(), &query.q)
        .await
        .map(Json)
        .map_err(refused)
}

/// Soulseek's songs as search results (admins only), each with how close it is to the words, to
/// be ranked together with MusicBrainz's: only the words go to slskd.
pub(super) async fn soulseek_candidates(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<SoulseekQuery>,
) -> Result<Json<Vec<Candidate>>, ApiError> {
    let slskd = state.sources.slskd.as_deref();
    request_search::soulseek_candidates(&state.pool, slskd, current.user.id, &query.q)
        .await?
        .map(Json)
        .map_err(refused)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SoulseekAsked {
    pub(super) q: String,
    /// MusicBrainz's albums for the same words, to say which Soulseek's users share.
    pub(super) albums: Vec<request_search::AlbumShown>,
}

/// One Soulseek search (admins only) read as songs and as album folders: Soulseek's songs as
/// search results, and which of the albums given its users share. Only the words go to slskd.
pub(super) async fn soulseek_found(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Json(asked): Json<SoulseekAsked>,
) -> Result<Json<request_search::SoulseekFound>, ApiError> {
    let slskd = state.sources.slskd.as_deref();
    let user = current.user.id;
    request_search::soulseek_found(&state.pool, slskd, user, &asked.q, &asked.albums)
        .await?
        .map(Json)
        .map_err(refused)
}

/// Movies and series on TMDB, music on MusicBrainz, each marked in the library, wanted, or
/// asked for already; a movie or series with its summary from the same TMDB answer.
pub(super) async fn search(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<request_search::Found>>, ApiError> {
    let found = request_search::search(
        &state.pool,
        state.sources.tmdb.as_deref(),
        state.musicbrainz.as_deref(),
        current.user.id,
        &query.kind,
        &query.q,
        query.artist.as_deref(),
    )
    .await?
    .map_err(refused)?;
    // A movie or series the user may not be shown is left out, as discovery leaves it out; for a
    // user with a highest rating, by its rating, fetched first when it isn't known.
    if current.access.limits_rating()
        && let Some(tmdb) = state.sources.tmdb.as_deref()
    {
        let titles: Vec<(bool, i64)> = found
            .iter()
            .filter_map(|c| c.tmdb_id.map(|id| (c.kind == "series", id)))
            .collect();
        crate::ratings::fetch_unknown(&state.pool, tmdb, &titles).await?;
    }
    let mut shown = Vec::with_capacity(found.len());
    // Artists looked up for portraits in this search, closest first, and until when: the
    // results are worth more than their pictures.
    let mut lookups = crate::artist_portraits::LOOKUPS;
    let until = tokio::time::Instant::now() + PORTRAITS_WAIT;
    for candidate in found {
        let keep = match candidate.tmdb_id {
            Some(id) => {
                let tv = candidate.kind == "series";
                current.access.shows_tmdb(&state.pool, tv, id).await?
            }
            None => true,
        };
        if keep {
            let seen = pictured(
                &state,
                &current.access,
                current.user.id,
                candidate,
                (&mut lookups, until),
            )
            .await?;
            shown.push(seen.into());
        }
    }
    Ok(Json(shown))
}

/// A result of a music search, with Deezer's id when it's Deezer's.
#[derive(Serialize)]
pub(super) struct MusicFound {
    #[serde(flatten)]
    found: request_search::Found,
    deezer_id: Option<i64>,
}

/// What a music search found, and which service found it.
#[derive(Serialize)]
pub(super) struct MusicSearch {
    /// "Deezer" or "MusicBrainz".
    source: &'static str,
    /// Whether MusicBrainz is on, to be searched for what Deezer doesn't have.
    musicbrainz: bool,
    results: Vec<MusicFound>,
}

/// Artists, albums or songs on Deezer while finding music there is on, the best known first;
/// on MusicBrainz, as [`search`] gives them, when it's off or Deezer doesn't answer. A route of
/// its own, so apps that ask for music by MusicBrainz's ids never meet a result without one.
pub(super) async fn search_music(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<MusicSearch>, ApiError> {
    let user = current.user.id;
    let asker = request_search::Asker {
        user_id: user,
        access: &current.access,
    };
    let (source, found) = request_search::search_music(
        &state.pool,
        state.deezer().await?,
        state.musicbrainz.as_deref(),
        &asker,
        &query.kind,
        &query.q,
        query.artist.as_deref(),
    )
    .await?
    .map_err(refused)?;
    let mut results = Vec::with_capacity(found.len());
    let mut lookups = crate::artist_portraits::LOOKUPS;
    let until = tokio::time::Instant::now() + PORTRAITS_WAIT;
    for mut candidate in found {
        let deezer_id = candidate.deezer_id;
        if deezer_id.is_none() {
            let budget = (&mut lookups, until);
            candidate = pictured(&state, &current.access, user, candidate, budget).await?;
        }
        results.push(MusicFound {
            found: candidate.into(),
            deezer_id,
        });
    }
    Ok(Json(MusicSearch {
        source,
        musicbrainz: state.musicbrainz.is_some(),
        results,
    }))
}

/// How long one search's results wait for artists' portraits to be looked up.
const PORTRAITS_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// A result as the user is shown it ([`request_search::as_seen_by`]), with its picture. A
/// movie's or series' poster as discovery gives one: a title Melete knows, or with posters of
/// titles not in the library on, any listed (and noted as listed). Music not in the library,
/// with its covers on (and MusicBrainz), gets its release group's cover, offered on the same
/// terms and fetched only when asked for; music in a library hidden from the user is not in the
/// library to them, and gets one just the same. An artist, with portraits on, gets its portrait
/// from Commons with its credit, looked up now when it isn't known and `lookups` has some left;
/// one only in libraries hidden from the user gets it just the same.
async fn pictured(
    state: &RequestState,
    access: &crate::access::Access,
    user: i64,
    mut candidate: Candidate,
    (lookups, until): (&mut usize, tokio::time::Instant),
) -> Result<Candidate, ApiError> {
    if let Some(id) = candidate.tmdb_id {
        let tv = candidate.kind == "series";
        let path = candidate.tmdb_poster.as_deref();
        let url = super::super::discover::poster(&state.pool, path, tv, id, user).await?;
        candidate.poster = url.as_str().map(str::to_owned);
    }
    let mut seen = request_search::as_seen_by(&state.pool, access, candidate).await?;
    let now = crate::db::unix_now();
    if state.musicbrainz.is_some() && !seen.in_library && seen.poster.is_none() {
        let group = seen.cover_group.as_deref();
        seen.poster = crate::search_covers::offer(&state.pool, group, user, now).await?;
    }
    if seen.kind == "artist"
        && let (Some(musicbrainz), Some(wikimedia)) = (&state.musicbrainz, &state.wikimedia)
    {
        let services = crate::artist_portraits::Services {
            musicbrainz,
            wikimedia,
        };
        let artist = seen.mb_artist_id.as_deref();
        let offer =
            crate::artist_portraits::offer(&state.pool, &services, artist, lookups, user, now);
        let offered = match tokio::time::timeout_at(until, offer).await {
            Ok(offered) => offered?,
            Err(_) => {
                // Those known already still show theirs.
                *lookups = 0;
                None
            }
        };
        (seen.poster, seen.poster_credit) = offered.unzip();
    }
    Ok(seen)
}

#[derive(Deserialize)]
pub(super) struct ListQuery {
    /// requested, approved or declined.
    pub(super) state: Option<String>,
    /// Everyone's, for an admin.
    #[serde(default)]
    pub(super) all: bool,
    /// movies, series, anime or music.
    pub(super) service: Option<String>,
    /// The kinds to list, comma-separated; left out for the kinds there were before books.
    pub(super) kinds: Option<String>,
    pub(super) limit: Option<i64>,
    pub(super) offset: Option<i64>,
}

#[derive(Serialize)]
pub(super) struct Page {
    pub(super) total: i64,
    pub(super) items: Vec<RequestView>,
}

pub(super) async fn list(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Page>, ApiError> {
    if query.all && !current.user.is_admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "everyone's requests are for admins",
        ));
    }
    if let Some(s) = query.state.as_deref()
        && !["requested", "approved", "declined"].contains(&s)
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "state is requested, approved or declined",
        ));
    }
    if let Some(s) = query.service.as_deref()
        && !["movies", "series", "anime", "music"].contains(&s)
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "service is movies, series, anime or music",
        ));
    }
    let kinds = kinds_asked(query.kinds.as_deref())?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let filter = requests::Filter {
        user_id: (!query.all).then_some(current.user.id),
        state: query.state.as_deref(),
        service: query.service.as_deref(),
        kinds: kinds.as_deref(),
    };
    let (total, items) = requests::list_by(&state.pool, filter, limit, offset).await?;
    Ok(Json(Page { total, items }))
}

/// The kinds a `kinds` parameter asks for: None, for the kinds there were before books, when
/// it's left out.
pub(crate) fn kinds_asked(kinds: Option<&str>) -> Result<Option<Vec<&'static str>>, ApiError> {
    kinds
        .map(requests::parse_kinds)
        .transpose()
        .map_err(|why| ApiError::new(StatusCode::BAD_REQUEST, why))
}

/// How many of a user's newest requests the stream follows.
pub(super) const FOLLOWED: i64 = 50;

#[derive(Deserialize)]
pub(super) struct EventsQuery {
    /// As [`ListQuery::kinds`].
    pub(super) kinds: Option<String>,
}

/// The user's own newest requests (of the kinds asked for) as `requests` events, sent again
/// whenever one of them changes: its state, or how it's getting on.
pub(super) async fn events(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<EventsQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>>, ApiError> {
    let user = current.user.id;
    let kinds = kinds_asked(query.kinds.as_deref())?;
    Ok(super::super::progress::stream(
        state.pool,
        &current,
        false,
        "requests",
        move |pool| {
            let kinds = kinds.clone();
            async move { newest(&pool, user, kinds.as_deref()).await }
        },
    ))
}

/// A user's [`FOLLOWED`] newest requests of `kinds` (None for those before books).
pub(crate) async fn newest(
    pool: &SqlitePool,
    user: i64,
    kinds: Option<&[&str]>,
) -> anyhow::Result<Vec<RequestView>> {
    let filter = requests::Filter {
        user_id: Some(user),
        kinds,
        ..requests::Filter::default()
    };
    Ok(requests::list_by(pool, filter, FOLLOWED, 0).await?.1)
}
