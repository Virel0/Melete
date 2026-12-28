//! Music to request from Deezer, for people looking for what's well known: Deezer's own order,
//! which puts the best known first, and MusicBrainz's results when Deezer is off or doesn't
//! answer. Deezer's results have no MusicBrainz ids, so what's in the library, wanted or asked
//! for already is told by title and artist, folded as searches compare them.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::deezer::{self, Album, Artist, Song};
use crate::search_keys::search_key;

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
                for c in &mut found {
                    c.closeness = how_close(q.trim(), &c.title, c.artist.as_deref());
                }
                mark_by_name(pool, asker, kind, &mut found).await?;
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

fn an_artist(a: Artist) -> Candidate {
    Candidate {
        kind: "artist".into(),
        deezer_id: Some(a.id),
        detail: a
            .fans
            .map(|n| counted(n, "fan on Deezer", "fans on Deezer")),
        title: a.name,
        ..Candidate::default()
    }
}

fn an_album(a: Album) -> Candidate {
    let kind = match a.kind.as_deref() {
        Some("album") => Some("Album"),
        Some("single") => Some("Single"),
        Some("ep") => Some("EP"),
        Some("compile") => Some("Compilation"),
        _ => None,
    };
    let songs = a.songs.map(|n| counted(n, "song", "songs"));
    let about: Vec<String> = [kind.map(str::to_owned), songs]
        .into_iter()
        .flatten()
        .collect();
    Candidate {
        kind: "album".into(),
        deezer_id: Some(a.id),
        artist: Some(a.artist().to_owned()).filter(|n| !n.is_empty()),
        detail: (!about.is_empty()).then(|| about.join(", ")),
        title: a.title,
        ..Candidate::default()
    }
}

fn a_song(s: Song) -> Candidate {
    let about: Vec<String> = [s.album().map(str::to_owned), s.duration.map(length)]
        .into_iter()
        .flatten()
        .collect();
    Candidate {
        kind: "song".into(),
        deezer_id: Some(s.id),
        artist: Some(s.artist().to_owned()).filter(|n| !n.is_empty()),
        detail: (!about.is_empty()).then(|| about.join(", ")),
        title: s.title,
        ..Candidate::default()
    }
}

/// Deezer's results in its order. It lists the same song or album once for each edition and
/// album it's on: only the first of a title and artist is kept.
async fn on_deezer(
    deezer: &deezer::Client,
    kind: &str,
    q: &str,
    artist: Option<&str>,
) -> anyhow::Result<Vec<Candidate>> {
    let words = [Some(q), artist];
    let words = words.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let found: Vec<Candidate> = match kind {
        "artist" => {
            // Two artists of a name are two artists.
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
    Ok(found
        .into_iter()
        .filter(|c| key(c).is_empty() || seen.insert(key(c)))
        .collect())
}

/// What a result is told by: its title and artist, folded, as the library's rows are keyed.
fn key(c: &Candidate) -> String {
    search_key(&[Some(&c.title), c.artist.as_deref()])
}

/// Marks results in a library the asker may see, wanted, or asked for by them already, all by
/// title and artist. An album in the library has its cover.
async fn mark_by_name(
    pool: &SqlitePool,
    asker: &Asker<'_>,
    kind: &str,
    found: &mut [Candidate],
) -> anyhow::Result<()> {
    let keys: Vec<String> = found.iter().map(key).filter(|k| !k.is_empty()).collect();
    if keys.is_empty() {
        return Ok(());
    }
    let here = in_library(pool, asker.access, kind, &keys).await?;
    let wanted: HashSet<String> = wanted(pool, kind).await?.into_iter().map(named).collect();
    let asked: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT id, title, artist FROM requests
         WHERE user_id = ? AND kind = ? AND state != 'declined' ORDER BY id",
    )
    .bind(asker.user_id)
    .bind(kind)
    .fetch_all(pool)
    .await?;
    let asked: HashMap<String, i64> = asked
        .into_iter()
        .map(|(id, title, artist)| (named((title, artist)), id))
        .collect();
    for c in found {
        let key = key(c);
        if key.is_empty() {
            continue;
        }
        if let Some(id) = here.get(&key) {
            c.in_library = true;
            c.poster = (kind == "album").then(|| format!("/api/v1/music/albums/{id}/cover"));
        }
        c.wanted = wanted.contains(&key);
        c.requested = asked.get(&key).copied();
    }
    Ok(())
}

fn named((title, artist): (String, Option<String>)) -> String {
    search_key(&[Some(&title), artist.as_deref()])
}

/// The library's rows with these keys that the asker may see, by key.
async fn in_library(
    pool: &SqlitePool,
    access: &Access,
    kind: &str,
    keys: &[String],
) -> anyhow::Result<HashMap<String, i64>> {
    let among = "search_key IN (SELECT value FROM json_each(?))";
    let (album, track) = (access.album_sql("a"), access.track_sql("t"));
    let sql = match kind {
        "artist" => format!(
            "SELECT ar.search_key, ar.id FROM music_artists ar WHERE ar.{among}
               AND (EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id
                       AND a.missing_since IS NULL AND {album})
                    OR EXISTS (SELECT 1 FROM music_track_artists ta
                       JOIN music_tracks t ON t.id = ta.track_id
                       WHERE ta.artist_id = ar.id AND t.missing_since IS NULL AND {track}))"
        ),
        "album" => format!(
            "SELECT a.search_key, a.id FROM music_albums a WHERE a.{among}
               AND a.missing_since IS NULL AND {album} ORDER BY a.id DESC"
        ),
        _ => format!(
            "SELECT t.search_key, t.id FROM music_tracks t WHERE t.{among}
               AND t.missing_since IS NULL AND {track}"
        ),
    };
    let rows: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(serde_json::to_string(keys)?)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

/// What's wanted and looked out for of a kind, by title and artist; an artist only when all
/// their music is.
async fn wanted(pool: &SqlitePool, kind: &str) -> sqlx::Result<Vec<(String, Option<String>)>> {
    let sql = match kind {
        "artist" => {
            "SELECT name, NULL FROM wanted_artists WHERE monitored = 1 AND monitor_new = 'all'"
        }
        "album" => {
            "SELECT w.title, a.name FROM wanted_albums w
             JOIN wanted_artists a ON a.id = w.wanted_artist_id
             WHERE w.monitored = 1 AND a.monitored = 1"
        }
        _ => "SELECT title, artist FROM wanted_songs",
    };
    sqlx::query_as(sql).fetch_all(pool).await
}

#[cfg(test)]
mod tests;
