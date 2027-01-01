//! Fixing the one track a download of a wanted song placed.

use super::*;
use crate::aoide::pending::by_name::same_artist;
use crate::library::tags::Tags;
use crate::song_youtube::choosing::{core_title, plain};

/// The song as it's wanted: what fills its track's tags' gaps.
#[derive(Debug, sqlx::FromRow)]
pub(super) struct WantedSong {
    pub(super) title: String,
    pub(super) artist: String,
    pub(super) album: Option<String>,
    pub(super) mb_recording_id: Option<String>,
    pub(super) mb_artist_id: Option<String>,
}

/// What a track's own tags say against the song it was fetched as: what to write over them, and
/// what to take out. A song shared on Soulseek is told by its file's name, and its tags are
/// whatever its sharer left, often a compilation's: the scan files it by those, so it would be
/// in the library under a name nobody asked for. A title, artist or album that says the same
/// as what's wanted, in its own words ("Creep (Remastered)", "Duo feat. X"), stays.
fn corrections(tags: &Tags, wanted: &WantedSong) -> (Vec<(ItemKey, String)>, Vec<ItemKey>) {
    let (mut set, mut clear) = (Vec::new(), Vec::new());
    let other = |tag: &Option<String>, same: &dyn Fn(&str) -> bool| {
        tag.as_deref().is_some_and(|t| !same(t))
    };
    if other(&tags.title, &|t| core_title(t) == core_title(&wanted.title)) {
        set.push((ItemKey::TrackTitle, wanted.title.clone()));
        clear.extend([ItemKey::MusicBrainzRecordingId, ItemKey::Isrc]);
    }
    if other(&tags.artist, &|t| same_artist(t, &wanted.artist)) {
        set.push((ItemKey::TrackArtist, wanted.artist.clone()));
        clear.extend([ItemKey::TrackArtists, ItemKey::MusicBrainzArtistId]);
    }
    // Filed under the artist it was asked for by, not a compilation's "Various Artists".
    if other(&tags.album_artist, &|t| same_artist(t, &wanted.artist)) || tags.compilation {
        set.push((ItemKey::AlbumArtist, wanted.artist.clone()));
        clear.extend([
            ItemKey::FlagCompilation,
            ItemKey::MusicBrainzReleaseArtistId,
        ]);
    }
    if let Some(album) = &wanted.album
        && other(&tags.album, &|t| plain(t) == plain(album))
    {
        set.push((ItemKey::AlbumTitle, album.clone()));
        // They're of the release it was shared from, and would file it there.
        clear.extend([
            ItemKey::MusicBrainzReleaseId,
            ItemKey::MusicBrainzReleaseGroupId,
            ItemKey::MusicBrainzTrackId,
        ]);
        // Another edition of the album has it at the same place; another album doesn't.
        if other(&tags.album, &|t| core_title(t) == core_title(album)) {
            clear.extend([
                ItemKey::TrackNumber,
                ItemKey::TrackTotal,
                ItemKey::DiscNumber,
                ItemKey::DiscTotal,
            ]);
        }
    }
    (set, clear)
}

/// Fixes the one track a download of wanted song `song` placed: its title,
/// artist and album where its tags lack them or name others, its MusicBrainz ids where they lack them, its ReplayGain (a track's only:
/// one track says nothing of an album's loudness), and its synced lyrics when they're on.
/// Returns the download's message; fails only when the library can't be written.
pub async fn fix_song(
    pool: &SqlitePool,
    fixes: &Fixes,
    download: i64,
    song: i64,
    track: &Path,
) -> Result<String, String> {
    let wanted: Option<WantedSong> = sqlx::query_as(
        "SELECT title, artist, album, mb_recording_id, mb_artist_id FROM wanted_songs WHERE id = ?",
    )
    .bind(song)
    .fetch_optional(pool)
    .await
    .map_err(|err| format!("the database: {err}"))?;
    let Some(wanted) = wanted else {
        return Ok("in the library".into());
    };
    let mut notes: Vec<String> = Vec::new();
    let tracks = [track.to_path_buf()];
    let (loudness, _) = measure(&fixes.tools, &tracks, &mut notes).await;
    let loudness = loudness.into_iter().next().flatten();
    let mut fill = vec![
        (ItemKey::TrackTitle, wanted.title.clone()),
        (ItemKey::TrackArtist, wanted.artist.clone()),
    ];
    if let Some(album) = &wanted.album {
        fill.push((ItemKey::AlbumTitle, album.clone()));
        fill.push((ItemKey::AlbumArtist, wanted.artist.clone()));
    }
    for (key, id) in [
        (ItemKey::MusicBrainzRecordingId, &wanted.mb_recording_id),
        (ItemKey::MusicBrainzArtistId, &wanted.mb_artist_id),
    ] {
        if let Some(id) = id {
            fill.push((key, id.clone()));
        }
    }
    let read = track.to_path_buf();
    let tags = tokio::task::spawn_blocking(move || crate::library::tags::read(&read)).await;
    let (mut set, clear) = match tags {
        Ok(Ok(tags)) => corrections(&tags, &wanted),
        // Tags that can't be read can't be written either, which tagging says.
        _ => Default::default(),
    };
    let named = !set.is_empty();
    if let Some(track) = loudness {
        set.push((ItemKey::ReplayGainTrackGain, gain(track)));
        set.push((ItemKey::ReplayGainTrackPeak, peak(track)));
    }
    let writes = Writes { fill, set, clear };
    match tag_track(&fixes.tools, track, download, writes).await? {
        None => {
            if named {
                notes.insert(0, "tagged as the song asked for".into());
            }
            if loudness.is_some() {
                notes.insert(0, "ReplayGain added".into());
            }
        }
        Some(name) => notes.push(format!("couldn't tag {name}")),
    }
    if let Some(client) = &fixes.lyrics {
        let album = wanted.album.as_deref().unwrap_or(&wanted.title);
        notes.push(lyrics(client, &wanted.artist, album, download, &tracks).await?);
    }
    Ok(match notes.as_slice() {
        [] => "in the library".into(),
        notes => format!("in the library; {}", notes.join("; ")),
    })
}
