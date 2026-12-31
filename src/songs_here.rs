//! Where a wanted song that came in is in the library: the track the scan made of its file, or
//! the track of its recording, or by its title and artist. A download that finished says only
//! that a file was put in place; whether anyone can find and play it is up to the scan, and to
//! what the file's own tags call it, so both are looked at here rather than taken for granted.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::aoide::pending::by_name;
use crate::song_youtube::choosing::core_title;

/// How a wanted song that came in stands in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// The library has a track of it.
    Here,
    /// Its file is in place, and the library hasn't been scanned since.
    Waiting,
    /// Its file was put in place, and the scan since then found no such track.
    Unseen,
    /// Its album came in without it, and it has no file of its own.
    NotOnAlbum,
}

impl Standing {
    /// What its progress says of it; none when it's simply here.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Standing::Here => None,
            Standing::Waiting => Some("its file is in place; it shows once the library is scanned"),
            Standing::Unseen => {
                Some("its file was put in place, but the library scan since then didn't find it")
            }
            Standing::NotOnAlbum => Some("its album came in without this song"),
        }
    }
}

/// The library's track of a song, named as its tags name it, which is what it's found under.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Track {
    /// The track's id.
    pub track_id: i64,
    /// Its title.
    pub title: String,
    /// Its artist; none when neither tags nor folders say.
    pub artist: Option<String>,
    /// The album it's shown on.
    pub album_id: i64,
    /// That album's title.
    pub album: String,
    /// That album's artist, or Various Artists.
    pub album_artist: String,
}

/// A wanted song that came in, and where it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Arrived {
    /// The wanted song's id.
    pub wanted_song_id: i64,
    /// Its title, as wanted.
    pub title: String,
    /// Its artist, as wanted.
    pub artist: String,
    /// The wanted album it's linked to, when its album is wanted for it.
    pub wanted_album_id: Option<i64>,
    /// How it stands.
    pub standing: Standing,
    /// The library's track of it, while there is one.
    pub track: Option<Track>,
    /// The file put in place for it, from the library's folder; none when none of its own was.
    pub file: Option<String>,
}

/// The files put in place for songs of the JSON list `?1`, each with its library, when it was
/// placed, and the track a scan made of it.
const PLACED: &str = "
    WITH files AS (
        SELECT d.wanted_song_id AS song, l.id AS library, l.last_scan_at AS scanned,
               d.updated_at AS placed_at,
               substr(p.value, length(rtrim(l.path, '/')) + 2) AS rel_path, d.id AS newest
        FROM downloads d JOIN json_each(d.placed) p
        JOIN libraries l ON l.kind = 'music'
            AND substr(p.value, 1, length(rtrim(l.path, '/')) + 1) = rtrim(l.path, '/') || '/'
        WHERE d.state = 'imported' AND json_valid(d.placed)
          AND d.wanted_song_id IN (SELECT value FROM json_each(?1))
        UNION ALL
        SELECT y.wanted_song_id, l.id, l.last_scan_at, y.updated_at, y.placed, 0
        FROM song_youtube y JOIN wanted_songs s ON s.id = y.wanted_song_id
        JOIN libraries l ON l.id = s.library_id
        WHERE y.state = 'imported' AND y.wanted_song_id IN (SELECT value FROM json_each(?1)))
    SELECT f.song, f.rel_path, coalesce(f.scanned > f.placed_at, 0) AS scanned_since, t.id AS track
    FROM files f
    LEFT JOIN music_tracks t ON t.library_id = f.library AND t.rel_path = f.rel_path
        AND t.missing_since IS NULL AND t.album_id IS NOT NULL
    ORDER BY f.song, t.id IS NULL, f.newest DESC";

/// A file put in place for a song: its path from the library's folder, whether the library was
/// scanned since, and the track the scan made of it.
struct Placed {
    rel_path: String,
    scanned_since: bool,
    track: Option<i64>,
}

/// The file of its own each of `songs` has, one the library has a track of first.
async fn placed(pool: &SqlitePool, songs: &[i64]) -> sqlx::Result<HashMap<i64, Placed>> {
    let rows: Vec<(i64, String, bool, Option<i64>)> = sqlx::query_as(PLACED)
        .bind(list(songs))
        .fetch_all(pool)
        .await?;
    let mut files = HashMap::new();
    for (song, rel_path, scanned_since, track) in rows {
        files.entry(song).or_insert(Placed {
            rel_path,
            scanned_since,
            track,
        });
    }
    Ok(files)
}

fn list(ids: &[i64]) -> String {
    serde_json::json!(ids).to_string()
}

fn of_file(file: &Placed) -> Standing {
    match (file.track, file.scanned_since) {
        (Some(_), _) => Standing::Here,
        (None, false) => Standing::Waiting,
        (None, true) => Standing::Unseen,
    }
}

/// How one wanted song stands; none when nothing came in for it, or its album did and the
/// library doesn't show that album yet. Cheap enough to ask for each song of a list: it doesn't
/// look for it by name over the whole library, as [`arrived`] does.
pub async fn standing(pool: &SqlitePool, song: i64) -> sqlx::Result<Option<Standing>> {
    let recording: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM wanted_songs s JOIN music_tracks t
             ON coalesce(t.mb_recording_id, t.match_recording_id) = s.mb_recording_id
             WHERE s.id = ? AND t.missing_since IS NULL AND t.album_id IS NOT NULL)",
    )
    .bind(song)
    .fetch_one(pool)
    .await?;
    if recording {
        return Ok(Some(Standing::Here));
    }
    if let Some(file) = placed(pool, &[song]).await?.get(&song) {
        return Ok(Some(of_file(file)));
    }
    // The tracks of its album, when that's here: whether it's one of them.
    let on_album: Vec<OnAlbum> = sqlx::query_as(
        "SELECT s.title AS song, s.length_seconds AS length, t.title AS track,
                t.duration_seconds AS duration
         FROM wanted_songs s
         JOIN wanted_albums w ON w.id = s.wanted_album_id
         JOIN music_albums a ON w.mb_release_group_id IN (a.mb_release_group_id, a.match_release_group_id)
         JOIN music_tracks t ON t.album_id = a.id AND t.missing_since IS NULL
         WHERE s.id = ? AND a.missing_since IS NULL",
    )
    .bind(song)
    .fetch_all(pool)
    .await?;
    if on_album.is_empty() {
        return Ok(None);
    }
    if on_album.iter().any(OnAlbum::named) {
        return Ok(Some(Standing::Here));
    }
    // One as long as it may be it, titled otherwise (in another script, say): not said either way.
    let maybe = on_album.iter().any(OnAlbum::as_long);
    Ok((!maybe).then_some(Standing::NotOnAlbum))
}

/// A wanted song beside a track of its album in the library.
#[derive(sqlx::FromRow)]
struct OnAlbum {
    song: String,
    length: Option<i64>,
    track: String,
    duration: Option<f64>,
}

impl OnAlbum {
    /// Whether the titles are the same song's, as the library is searched for songs asked for.
    fn named(&self) -> bool {
        let song = core_title(&self.song);
        !song.is_empty() && song == core_title(&self.track)
    }

    /// Whether the track is as long as the song within a few seconds, or either length isn't
    /// known.
    fn as_long(&self) -> bool {
        match (self.length, self.duration) {
            (Some(length), Some(duration)) => (length as f64 - duration).abs() <= 3.0,
            _ => true,
        }
    }
}

#[derive(sqlx::FromRow)]
struct Song {
    id: i64,
    title: String,
    artist: String,
    wanted_album_id: Option<i64>,
}

/// Every wanted song that came in, by artist and title, each with the library's track of it.
pub async fn arrived(pool: &SqlitePool) -> sqlx::Result<Vec<Arrived>> {
    let songs: Vec<Song> = sqlx::query_as(
        "SELECT id, title, artist, wanted_album_id FROM wanted_songs
         ORDER BY artist COLLATE NOCASE, title COLLATE NOCASE, id",
    )
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = songs.iter().map(|s| s.id).collect();
    let files = placed(pool, &ids).await?;
    // Those with no track of their own file's are looked for by recording and name.
    let rest: Vec<i64> = ids
        .into_iter()
        .filter(|id| files.get(id).is_none_or(|f| f.track.is_none()))
        .collect();
    let named = by_name::tracks(pool, &rest).await?;
    let track_of = |song: i64| {
        let own = files.get(&song).and_then(|f| f.track);
        own.or_else(|| named.get(&song).copied())
    };
    let tracks = tracks(pool, songs.iter().filter_map(|s| track_of(s.id)).collect()).await?;
    let mut all = Vec::new();
    for song in songs {
        let track = track_of(song.id).and_then(|id| tracks.get(&id).cloned());
        let file = files.get(&song.id);
        let standing = match (&track, file) {
            (Some(_), _) => Standing::Here,
            (None, Some(file)) => of_file(file),
            (None, None) if song.wanted_album_id.is_some() => {
                match standing(pool, song.id).await? {
                    Some(Standing::NotOnAlbum) => Standing::NotOnAlbum,
                    _ => continue,
                }
            }
            (None, None) => continue,
        };
        all.push(Arrived {
            wanted_song_id: song.id,
            title: song.title,
            artist: song.artist,
            wanted_album_id: song.wanted_album_id,
            standing,
            track,
            file: file.map(|f| f.rel_path.clone()),
        });
    }
    Ok(all)
}

/// The library's tracks `ids`, by id.
async fn tracks(pool: &SqlitePool, ids: HashSet<i64>) -> sqlx::Result<HashMap<i64, Track>> {
    let ids: Vec<i64> = ids.into_iter().collect();
    let rows: Vec<Track> = sqlx::query_as(
        "SELECT t.id AS track_id, t.title, t.artist, a.id AS album_id, a.title AS album,
                a.artist_name AS album_artist
         FROM music_tracks t JOIN music_albums a ON a.id = t.album_id
         WHERE t.id IN (SELECT value FROM json_each(?)) AND t.missing_since IS NULL
           AND a.missing_since IS NULL",
    )
    .bind(list(&ids))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|t| (t.track_id, t)).collect())
}

#[cfg(test)]
mod tests;
