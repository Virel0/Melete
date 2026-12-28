//! What a Deezer artist, album or song is on MusicBrainz, when someone asks for it. Requests and
//! the wanted list go by MusicBrainz's ids, and names alone don't tell two artists called the
//! same apart, so each is matched by more than its name:
//!
//! - a song by its ISRC, and without a fit (or an answer in a few seconds) it's asked for by
//!   its title and artist, as a song always could be;
//! - an album by its title, artist and type when MusicBrainz has just one such, else by its
//!   barcode, which one album has;
//! - an artist by their albums: the one of that name who made several of them.
//!
//! What can't be told for sure is refused, saying so: the wrong artist's whole music would
//! otherwise be fetched.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::{Album, Client, Song};
use crate::musicbrainz::{self, Credit, ReleaseGroupDetail};
use crate::named_covers::client::same_name;
use crate::requests::{NewRequest, Refused};
use crate::search_keys::fold;

/// How long it's asked about a song, which can be asked for without it.
const SONG_PATIENCE: Duration = Duration::from_secs(8);
/// Titles an artist is told by at most.
const MOST_TITLES: usize = 12;
/// MusicBrainz's stand-in for a compilation's artists: no one whose music can be asked for.
const VARIOUS_ARTISTS: &str = "89ad4ac3-39f7-470e-963a-56509c546377";

/// `new`, asked for by its `deezer_id`, as it's asked for by MusicBrainz's id, or for a song
/// MusicBrainz doesn't have (or can't say in time), by its title and artist. MusicBrainz is asked
/// about an artist or album for `patience`, all its questions together.
///
/// # Errors
///
/// [`Refused`] when it names anything else too, Deezer has no such thing, either service
/// doesn't answer, or MusicBrainz's can't be told for sure.
pub async fn on_musicbrainz(
    deezer: Option<&Client>,
    mb: Option<&musicbrainz::Client>,
    new: NewRequest,
    patience: Duration,
) -> Result<NewRequest, Refused> {
    let id = match new.deezer_id {
        Some(id) if id > 0 => id,
        _ => return Err(Refused::Invalid("deezer_id isn't a Deezer id".into())),
    };
    let named_twice = [
        &new.mb_artist_id,
        &new.mb_release_group_id,
        &new.mb_recording_id,
        &new.title,
        &new.artist,
    ]
    .iter()
    .any(|v| v.is_some());
    if named_twice || new.tmdb_id.is_some() || new.season.is_some() {
        return Err(Refused::Invalid(
            "something found on Deezer is asked for by deezer_id alone".into(),
        ));
    }
    if !matches!(new.kind.as_str(), "artist" | "album" | "song") {
        return Err(Refused::Invalid(
            "deezer_id is for an artist, album or song".into(),
        ));
    }
    let Some(deezer) = deezer else {
        return Err(Refused::Conflict(
            "finding music on Deezer is off; an admin can turn it on under Outside services".into(),
        ));
    };
    let new = NewRequest {
        deezer_id: None,
        ..new
    };
    match new.kind.as_str() {
        "song" => {
            let song = answered("song", deezer.song(id).await)?;
            Ok(as_song(new, &song, song_id(mb, &song).await))
        }
        kind => {
            let mb = mb.ok_or(Refused::NoMusicBrainz)?;
            let found = async {
                if kind == "artist" {
                    artist_id(deezer, mb, id).await
                } else {
                    album_id(deezer, mb, id).await
                }
            };
            let found = tokio::time::timeout(patience, found)
                .await
                .unwrap_or(Err(Refused::Outside("MusicBrainz")))?;
            Ok(if new.kind == "artist" {
                NewRequest {
                    mb_artist_id: Some(found),
                    ..new
                }
            } else {
                NewRequest {
                    mb_release_group_id: Some(found),
                    ..new
                }
            })
        }
    }
}

/// What an artist or album is called on Deezer, and who an album is by; None when Deezer has no
/// such thing or doesn't answer.
pub async fn called(deezer: &Client, kind: &str, id: i64) -> Option<(String, Option<String>)> {
    if kind == "artist" {
        let artist = deezer.artist(id).await.ok()??;
        return Some((artist.name, None));
    }
    let album = deezer.album(id).await.ok()??;
    let artist = Some(album.artist().to_owned()).filter(|a| !a.is_empty());
    Some((album.title, artist))
}

/// What Deezer has under an id, or why there's nothing.
fn answered<T>(what: &str, found: anyhow::Result<Option<T>>) -> Result<T, Refused> {
    match found {
        Ok(Some(found)) => Ok(found),
        Ok(None) => Err(Refused::Invalid(format!("Deezer has no such {what}"))),
        Err(err) => {
            tracing::warn!(error = %err, "looking up what's asked for on Deezer failed");
            Err(Refused::Outside("Deezer"))
        }
    }
}

fn unanswered(err: musicbrainz::Error) -> Refused {
    tracing::warn!(error = %err, "finding something of Deezer's on MusicBrainz failed");
    Refused::Outside("MusicBrainz")
}

/// Why something isn't asked for: MusicBrainz's can't be told for sure.
fn unsure(what: &str, name: &str) -> Refused {
    Refused::Invalid(format!(
        "it can't be told for sure which {what} on MusicBrainz “{name}” is, so nothing was asked for; look for it on MusicBrainz instead"
    ))
}

/// A song as it's asked for: by its recording when it's known, else by name.
fn as_song(new: NewRequest, song: &Song, recording: Option<String>) -> NewRequest {
    match recording {
        Some(id) => NewRequest {
            mb_recording_id: Some(id),
            ..new
        },
        None => NewRequest {
            title: Some(song.title.trim().to_owned()),
            artist: Some(song.artist().to_owned()),
            ..new
        },
    }
}

/// The recording with the song's ISRC, when it has its title (guests and versions in brackets
/// aside, which each writes its own way) and artist too: codes are sometimes given to the wrong
/// recording.
async fn song_id(mb: Option<&musicbrainz::Client>, song: &Song) -> Option<String> {
    let code = song.isrc.as_deref()?;
    let found = tokio::time::timeout(SONG_PATIENCE, mb?.songs_with_isrc(code)).await;
    let mut songs = found.ok()?.ok()?;
    // Its title in full before one that differs in brackets: another version, by mistake.
    songs.sort_by_key(|s| !same_name(&s.title, &song.title));
    songs
        .into_iter()
        .find(|s| {
            same_name(bare(&s.title), bare(&song.title)) && by(&s.artist_credit, song.artist())
        })
        .map(|s| s.id)
}

/// Whether a credit is `artist`'s: its whole line, or its first name, as Deezer names only the
/// main artist.
fn by(credits: &[Credit], artist: &str) -> bool {
    same_name(&musicbrainz::credit_line(credits), artist)
        || credits
            .first()
            .is_some_and(|c| same_name(&c.name, artist) || same_name(&c.artist.name, artist))
}

/// Whether MusicBrainz's type is the one Deezer says; anything is when Deezer says none.
fn same_type(group: &ReleaseGroupDetail, album: &Album) -> bool {
    match (album.kind.as_deref(), group.primary_type.as_deref()) {
        (Some("compile"), theirs) => theirs == Some("Album"),
        (Some(kind), Some(theirs)) => theirs.eq_ignore_ascii_case(kind),
        _ => true,
    }
}

/// The album's release group: the only one of its title, artist and type, else the one its
/// barcode is on.
async fn album_id(deezer: &Client, mb: &musicbrainz::Client, id: i64) -> Result<String, Refused> {
    let album = answered("album", deezer.album(id).await)?;
    let title = album.title.trim().to_owned();
    let called = mb
        .albums_called(std::slice::from_ref(&title), album.artist())
        .await
        .map_err(unanswered)?;
    let same: BTreeSet<String> = called
        .into_iter()
        .filter(|g| same_name(&g.title, &title) && by(&g.artist_credit, album.artist()))
        .filter(|g| same_type(g, &album))
        .map(|g| g.id)
        .collect();
    if let [one] = Vec::from_iter(&same)[..] {
        return Ok(one.clone());
    }
    let barcode = album.barcode.as_deref().unwrap_or_default();
    let printed: BTreeSet<String> = mb
        .with_barcode(barcode)
        .await
        .map_err(unanswered)?
        .into_iter()
        .filter(|r| by(&r.artist_credit, album.artist()))
        .map(|r| r.release_group.id)
        .collect();
    match Vec::from_iter(printed)[..] {
        [ref one] => Ok(one.clone()),
        _ => Err(unsure("album", &title)),
    }
}

/// A title without its edition, version or guests in brackets: "Stick Season (Deluxe)" is
/// "Stick Season".
fn bare(title: &str) -> &str {
    match title.find(['(', '[']) {
        Some(at) if !title[..at].trim().is_empty() => title[..at].trim(),
        _ => title.trim(),
    }
}

/// The titles an artist is told by: albums before EPs and singles, each once, and none that is
/// only their name, which another of the name has too.
fn titles(mut albums: Vec<Album>, name: &str) -> Vec<String> {
    albums.sort_by_key(|a| match a.kind.as_deref() {
        Some("album") => 0,
        Some("ep") => 1,
        _ => 2,
    });
    let mut seen = BTreeSet::new();
    albums
        .iter()
        .map(|a| bare(&a.title))
        .filter(|t| !fold(t).is_empty() && fold(t) != fold(name) && seen.insert(fold(t)))
        .take(MOST_TITLES)
        .map(str::to_owned)
        .collect()
}

/// The artist's id: of those of their name, the one who made their albums.
async fn artist_id(deezer: &Client, mb: &musicbrainz::Client, id: i64) -> Result<String, Refused> {
    let artist = answered("artist", deezer.artist(id).await)?;
    let name = artist.name.trim();
    let albums = answered("artist", deezer.artist_albums(id).await.map(Some))?;
    let titles = titles(albums, name);
    let groups = mb.albums_called(&titles, name).await.map_err(unanswered)?;
    who(&groups, name, &titles).ok_or_else(|| unsure("artist", name))
}

/// Which artist called `name` made the most of `titles`: at least two of them and a third of
/// them all, and more than twice as many as anyone else of the name, as another band of the
/// name can have an album or two called the same ("Live", "Home").
fn who(groups: &[ReleaseGroupDetail], name: &str, titles: &[String]) -> Option<String> {
    let titles: BTreeSet<String> = titles.iter().map(|t| fold(t)).collect();
    let mut made: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for group in groups {
        let title = fold(&group.title);
        if !titles.contains(&title) {
            continue;
        }
        for credit in &group.artist_credit {
            let called = same_name(&credit.artist.name, name) || same_name(&credit.name, name);
            if called && credit.artist.id != VARIOUS_ARTISTS {
                let theirs = made.entry(credit.artist.id.as_str()).or_default();
                theirs.insert(title.clone());
            }
        }
    }
    let mut counted: Vec<(usize, &str)> = made.iter().map(|(id, t)| (t.len(), *id)).collect();
    counted.sort_unstable_by(|a, b| b.cmp(a));
    let (most, id) = *counted.first()?;
    let next = counted.get(1).map_or(0, |(n, _)| *n);
    let enough = most >= 2 && 3 * most >= titles.len() && most > 2 * next;
    enough.then(|| id.to_owned())
}

#[cfg(test)]
mod tests;
