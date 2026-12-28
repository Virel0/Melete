//! Music to request from Deezer, for people looking for what's well known: Deezer's own order,
//! which puts the best known first, and MusicBrainz's results when Deezer is off or doesn't
//! answer. Deezer's results have no MusicBrainz ids, so what's in the library, wanted or asked
//! for already is told by title and artist, folded as searches compare them, and for an album by
//! its type or size too: a single is often called what its album is.

use std::collections::HashSet;

use super::*;
use crate::deezer::pictures::{self, Picture};
use crate::deezer::{self, Album, Artist, Song};
use crate::search_keys::{fold, search_key};

/// Where a music search's results are from.
pub const DEEZER: &str = "Deezer";
/// See [`DEEZER`].
pub const MUSICBRAINZ: &str = "MusicBrainz";

/// Who's searching: what they may see, and whose requests are theirs.
pub struct Asker<'a> {
    /// Their user id.
    pub user_id: i64,
    /// The libraries they may see.
    pub access: &'a Access,
}

/// Searches Deezer for `q` (an artist, album or song, by `artist` when given), and MusicBrainz
/// when there's no Deezer client or it doesn't answer. Gives which of them answered. Deezer's
/// results are marked as the asker sees the library; MusicBrainz's are [`search`]'s, still to be
/// ([`as_seen_by`]).
///
/// # Errors
///
/// The inner [`Refused`] as [`search`] gives one, or when neither service answers; the outer
/// error when the database fails.
pub async fn search_music(
    pool: &SqlitePool,
    deezer: Option<&deezer::Client>,
    mb: Option<&musicbrainz::Client>,
    asker: &Asker<'_>,
    kind: &str,
    q: &str,
    artist: Option<&str>,
) -> anyhow::Result<Result<(&'static str, Vec<Candidate>), Refused>> {
    if !matches!(kind, "artist" | "album" | "song") {
        return Ok(Err(Refused::Invalid(
            "kind is artist, album or song".into(),
        )));
    }
    let artist = match usable(kind, q, artist) {
        Ok(artist) => artist,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(deezer) = deezer {
        match on_deezer(deezer, kind, q.trim(), artist).await {
            Ok(mut found) => {
                mark_by_name(pool, asker, kind, &mut found).await?;
                picture(pool, asker.user_id, &mut found).await?;
                let close = |mut c: Candidate| {
                    c.closeness = how_close(q.trim(), &c.title, c.artist.as_deref());
                    c
                };
                let found = found.into_iter().map(|l| close(l.candidate)).collect();
                return Ok(Ok((DEEZER, found)));
            }
            Err(err) if mb.is_none() => return Ok(Err(outside(DEEZER, err))),
            Err(err) => {
                tracing::warn!(error = %err, "Deezer's search failed; asking MusicBrainz instead");
            }
        }
    }
    let found = search(pool, None, mb, asker.user_id, kind, q, artist).await?;
    Ok(found.map(|found| (MUSICBRAINZ, found)))
}

/// 3:07, for 187 seconds.
fn length(seconds: i64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// A count with its thousands apart: 1,234,567.
fn thousands(n: i64) -> String {
    let digits = n.max(0).to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn counted(n: i64, one: &str, more: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { more })
}

/// A result of Deezer's, with what tells an album from another of its title and artist.
struct Listed {
    candidate: Candidate,
    /// `Album`, `Single` or `EP`, as MusicBrainz names them.
    kind: Option<&'static str>,
    /// How many songs an album has.
    songs: Option<i64>,
    /// Its picture on Deezer.
    picture: Option<Picture>,
}

impl Listed {
    fn plain(candidate: Candidate, picture: Option<Picture>) -> Self {
        Listed {
            candidate,
            kind: None,
            songs: None,
            picture,
        }
    }

    fn name(&self) -> Name {
        Name::of(&self.candidate.title, self.candidate.artist.as_deref())
    }

    /// Whether an album of the type `theirs` can be this one; any can when either isn't known.
    fn of_kind(&self, theirs: Option<&str>) -> bool {
        self.kind
            .zip(theirs)
            .is_none_or(|(ours, theirs)| ours.eq_ignore_ascii_case(theirs))
    }
}

/// A title and artist as they're compared: folded, but a title of signs alone ("+", "÷
/// (Deluxe)"), which folds to nothing, as it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Name {
    title: String,
    artist: String,
}

impl Name {
    fn of(title: &str, artist: Option<&str>) -> Self {
        let words = title.split(['(', '[']).next().unwrap_or_default();
        let signs = !words.trim().is_empty() && fold(words).is_empty();
        Name {
            title: if signs || fold(title).is_empty() {
                title.trim().to_lowercase()
            } else {
                fold(title)
            },
            artist: fold(artist.unwrap_or_default()),
        }
    }
}

fn an_artist(a: Artist) -> Listed {
    let picture = a.picture();
    let artist = Candidate {
        kind: "artist".into(),
        deezer_id: Some(a.id),
        detail: a
            .fans
            .map(|n| counted(n, "fan on Deezer", "fans on Deezer")),
        title: a.name,
        ..Candidate::default()
    };
    Listed::plain(artist, picture)
}

fn an_album(a: Album) -> Listed {
    let (said, kind) = match a.kind.as_deref() {
        Some("album") => (Some("Album"), Some("Album")),
        Some("single") => (Some("Single"), Some("Single")),
        Some("ep") => (Some("EP"), Some("EP")),
        // An album with a second type on MusicBrainz.
        Some("compile") => (Some("Compilation"), Some("Album")),
        _ => (None, None),
    };
    let songs = a.songs.map(|n| counted(n, "song", "songs"));
    let about: Vec<String> = [said.map(str::to_owned), songs]
        .into_iter()
        .flatten()
        .collect();
    Listed {
        kind,
        songs: a.songs,
        picture: a.picture(),
        candidate: Candidate {
            kind: "album".into(),
            deezer_id: Some(a.id),
            artist: Some(a.artist().to_owned()).filter(|n| !n.is_empty()),
            detail: (!about.is_empty()).then(|| about.join(", ")),
            title: a.title,
            ..Candidate::default()
        },
    }
}

fn a_song(s: Song) -> Listed {
    let about: Vec<String> = [s.album().map(str::to_owned), s.duration.map(length)]
        .into_iter()
        .flatten()
        .collect();
    let picture = s.picture();
    let song = Candidate {
        kind: "song".into(),
        deezer_id: Some(s.id),
        artist: Some(s.artist().to_owned()).filter(|n| !n.is_empty()),
        detail: (!about.is_empty()).then(|| about.join(", ")),
        title: s.title,
        ..Candidate::default()
    };
    Listed::plain(song, picture)
}

/// Deezer's results in its order. It lists the same song or album once for each edition and
/// album it's on: only the first of a title, artist and type is kept. Two artists of a name are
/// two artists.
async fn on_deezer(
    deezer: &deezer::Client,
    kind: &str,
    q: &str,
    artist: Option<&str>,
) -> anyhow::Result<Vec<Listed>> {
    let words = [Some(q), artist];
    let words = words.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut found: Vec<Listed> = match kind {
        "artist" => {
            let found = deezer.artists(&words).await?;
            return Ok(found.into_iter().map(an_artist).collect());
        }
        "album" => {
            let found = deezer.albums(&words).await?;
            found.into_iter().map(an_album).collect()
        }
        _ => {
            let found = deezer.songs(&words).await?;
            found.into_iter().map(a_song).collect()
        }
    };
    let mut seen = HashSet::new();
    found.retain(|l| seen.insert((l.name(), l.kind)));
    Ok(found)
}

/// Something here by its name: its id, and an album's type or how many of its songs are here.
struct Here {
    name: Name,
    id: i64,
    kind: Option<String>,
    songs: i64,
}

/// Up to this many songs make a single.
const SINGLE: i64 = 3;

impl Here {
    /// Whether it can be `listed`: of its name, of its type when that's known, and not a single
    /// where that's an album or the other way round.
    fn is(&self, listed: &Listed, name: &Name) -> bool {
        let alike = match listed.songs {
            Some(songs) if self.songs > 0 && songs > 0 => {
                (songs <= SINGLE) == (self.songs <= SINGLE)
            }
            _ => true,
        };
        self.name == *name && listed.of_kind(self.kind.as_deref()) && alike
    }
}

/// Marks results in a library the asker may see, wanted, or asked for by them already, by title
/// and artist. An album in the library has its cover from there.
async fn mark_by_name(
    pool: &SqlitePool,
    asker: &Asker<'_>,
    kind: &str,
    found: &mut [Listed],
) -> anyhow::Result<()> {
    if found.is_empty() {
        return Ok(());
    }
    let here = in_library(pool, asker.access, kind, found).await?;
    let wanted = wanted(pool, kind).await?;
    let asked = asked_for(pool, asker.user_id, kind).await?;
    for listed in found {
        let name = listed.name();
        let first = |among: &[Here]| among.iter().find(|h| h.is(listed, &name)).map(|h| h.id);
        let (in_library, wanted, requested) = (first(&here), first(&wanted), first(&asked));
        let c = &mut listed.candidate;
        c.in_library = in_library.is_some();
        c.poster = in_library
            .filter(|_| kind == "album")
            .map(|id| format!("/api/v1/music/albums/{id}/cover"));
        c.wanted = wanted.is_some();
        c.requested = requested;
    }
    Ok(())
}

/// Gives results with no cover from the library Deezer's own picture, while those are on, for
/// `user`.
async fn picture(pool: &SqlitePool, user: i64, found: &mut [Listed]) -> anyhow::Result<()> {
    let bare = |l: &&mut Listed| l.candidate.poster.is_none();
    let wanted = found.iter().filter(|l| l.candidate.poster.is_none());
    let wanted: HashSet<Picture> = wanted.filter_map(|l| l.picture.clone()).collect();
    let offered = pictures::offer(pool, &wanted, user, crate::db::unix_now()).await?;
    for listed in found.iter_mut().filter(bare) {
        let picture = listed.picture.as_ref().filter(|p| offered.contains(p));
        listed.candidate.poster = picture.map(Picture::url);
    }
    Ok(())
}

/// A row as these queries give one: id, title, artist, type and songs.
type Row = (i64, String, Option<String>, Option<String>, i64);

fn named(rows: Vec<Row>) -> Vec<Here> {
    rows.into_iter()
        .map(|(id, title, artist, kind, songs)| Here {
            name: Name::of(&title, artist.as_deref()),
            id,
            kind,
            songs,
        })
        .collect()
}

/// The library's rows that may be one of `found` and that the asker may see.
async fn in_library(
    pool: &SqlitePool,
    access: &Access,
    kind: &str,
    found: &[Listed],
) -> anyhow::Result<Vec<Here>> {
    let keys: Vec<String> = found
        .iter()
        .map(|l| search_key(&[Some(&l.candidate.title), l.candidate.artist.as_deref()]))
        .collect();
    let among = "search_key IN (SELECT value FROM json_each(?))";
    let (album, track) = (access.album_sql("a"), access.track_sql("t"));
    let sql = match kind {
        "artist" => format!(
            "SELECT ar.id, ar.name, NULL, NULL, 0 FROM music_artists ar WHERE ar.{among}
               AND (EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id
                       AND a.missing_since IS NULL AND {album})
                    OR EXISTS (SELECT 1 FROM music_track_artists ta
                       JOIN music_tracks t ON t.id = ta.track_id
                       WHERE ta.artist_id = ar.id AND t.missing_since IS NULL AND {track}))"
        ),
        "album" => format!(
            "SELECT a.id, a.title, a.artist_name, NULL,
                 (SELECT count(*) FROM music_tracks t
                  WHERE t.album_id = a.id AND t.missing_since IS NULL)
             FROM music_albums a WHERE a.{among}
               AND a.missing_since IS NULL AND {album} ORDER BY a.id"
        ),
        _ => format!(
            "SELECT t.id, t.title, t.artist, NULL, 0 FROM music_tracks t WHERE t.{among}
               AND t.missing_since IS NULL AND {track}"
        ),
    };
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(serde_json::to_string(&keys)?)
        .fetch_all(pool)
        .await?;
    Ok(named(rows))
}

/// What's wanted and looked out for of a kind; an artist only when all their music is.
async fn wanted(pool: &SqlitePool, kind: &str) -> sqlx::Result<Vec<Here>> {
    let sql = match kind {
        "artist" => {
            "SELECT id, name, NULL, NULL, 0 FROM wanted_artists
             WHERE monitored = 1 AND monitor_new = 'all'"
        }
        "album" => {
            "SELECT w.id, w.title, a.name, w.album_type, 0 FROM wanted_albums w
             JOIN wanted_artists a ON a.id = w.wanted_artist_id
             WHERE w.monitored = 1 AND a.monitored = 1"
        }
        _ => "SELECT id, title, artist, NULL, 0 FROM wanted_songs",
    };
    sqlx::query_as(sql).fetch_all(pool).await.map(named)
}

/// What the user has asked for of a kind and still stands, the newest first.
async fn asked_for(pool: &SqlitePool, user_id: i64, kind: &str) -> sqlx::Result<Vec<Here>> {
    sqlx::query_as(
        "SELECT r.id, r.title, r.artist, w.album_type, 0 FROM requests r
         LEFT JOIN wanted_albums w ON w.mb_release_group_id = r.mb_release_group_id
         WHERE r.user_id = ? AND r.kind = ? AND r.state != 'declined' ORDER BY r.id DESC",
    )
    .bind(user_id)
    .bind(kind)
    .fetch_all(pool)
    .await
    .map(named)
}

#[cfg(test)]
mod tests;
