//! Checking what a Soulseek download's tracks really are before they're imported. A Soulseek
//! result's quality is read from its files' names and what the sharer's client says of them, so
//! a file named `.flac` that is really an MP3, or FLAC in an Ogg container, passes for what its
//! name says. Once downloaded, ffprobe says what each track is. A track whose content isn't what
//! its name says is imported as what it is, named for it, when that still meets the album's or
//! song's music profile and matches the rest of the album; otherwise the download is unsuitable.

use super::*;
use crate::music_profiles::{self, MusicProfile};
use crate::music_release::MusicRelease;
use crate::probe::ProbeError;

/// One track whose content isn't what its name says.
struct Misnamed {
    /// Its place in the plan.
    index: usize,
    /// Its name, as downloaded.
    name: String,
    /// What it is ("it's MP3, not FLAC").
    reason: String,
    /// The extension its content takes.
    extension: &'static str,
    /// Its quality, by Lidarr's names.
    quality: &'static str,
}

/// Checks what each track in `plan` is, and renames in the plan those named for something they
/// aren't, so they're placed as what they are. Returns a note for each renamed track, or why the
/// download is unsuitable (or can't be checked now).
pub(super) async fn check(
    pool: &SqlitePool,
    ffprobe: &Path,
    id: i64,
    plan: &mut Plan,
) -> anyhow::Result<Result<Vec<String>, Stop>> {
    let mut misnamed = Vec::new();
    for (index, file) in plan.files.iter().enumerate() {
        if !transfer::has_extension(&file.name, AUDIO_EXTENSIONS) {
            continue;
        }
        let info = match crate::probe::probe(ffprobe, Path::new(&file.remote)).await {
            Ok(info) => info,
            // Nothing to go by: it's imported as its name says, as it always was.
            Err(ProbeError::Failed(why)) => {
                tracing::warn!(
                    download = id,
                    file = file.name,
                    why,
                    "ffprobe can't read a track"
                );
                continue;
            }
            Err(err) => {
                return Ok(Err(Stop::Retry(format!(
                    "checking what {} is: {err}",
                    file.name
                ))));
            }
        };
        let stream = info.audio.first();
        let codec = stream.map(|a| a.codec.as_str());
        let container = info.container.as_deref().unwrap_or_default();
        let Some(reason) = album_fix::mismatch(Path::new(&file.name), container, codec) else {
            continue;
        };
        let Some((extension, kind)) = content_kind(container, codec) else {
            return Ok(Err(Stop::Unsuitable(format!(
                "{} isn't music a library takes ({reason})",
                file.name
            ))));
        };
        // Only a lossless codec has a bit depth, so FLAC 24bit is told from FLAC, and ALAC
        // from AAC in an m4a (counted as 16-bit when ffprobe doesn't say).
        let depth = stream
            .and_then(|a| a.bit_depth)
            .or_else(|| matches!(codec, Some("alac")).then_some(16));
        let kbps = info.bit_rate.map(|bits| bits / 1000);
        misnamed.push(Misnamed {
            index,
            name: file.name.clone(),
            reason,
            extension,
            quality: crate::soulseek::quality_of(kind, kbps, depth, None),
        });
    }
    if misnamed.is_empty() {
        return Ok(Ok(Vec::new()));
    }
    if let Some(stop) = unsuitable(pool, id, plan, &misnamed).await? {
        return Ok(Err(stop));
    }
    let mut notes = Vec::new();
    for track in &misnamed {
        let renamed = Path::new(&track.name)
            .with_extension(track.extension)
            .to_string_lossy()
            .into_owned();
        let folder = plan.files[track.index].folder.clone();
        if plan
            .files
            .iter()
            .any(|f| f.folder == folder && f.name == renamed)
        {
            return Ok(Err(Stop::Unsuitable(format!(
                "{} ({}) can't be named {renamed}, which another of its files is",
                track.name, track.reason
            ))));
        }
        notes.push(format!(
            "{} imported as {renamed} ({})",
            track.name, track.reason
        ));
        plan.files[track.index].name = renamed;
    }
    Ok(Ok(notes))
}

/// Why the download is unsuitable as its tracks really are: a quality its profile doesn't
/// allow, tracks no longer all of one quality, or no profile to check against.
async fn unsuitable(
    pool: &SqlitePool,
    id: i64,
    plan: &Plan,
    misnamed: &[Misnamed],
) -> anyhow::Result<Option<Stop>> {
    let first = &misnamed[0];
    let what = |track: &Misnamed| format!("{} is {} ({})", track.name, track.quality, track.reason);
    let Some((profile, quality)) = wanted(pool, id).await? else {
        return Ok(Some(Stop::Unsuitable(format!(
            "{}, and there's no music profile to check it against",
            what(first)
        ))));
    };
    for track in misnamed {
        let release = MusicRelease {
            quality: track.quality,
            year: None,
            source: None,
        };
        let decided = music_profiles::decide(&profile, &release);
        if !decided.accepted {
            return Ok(Some(Stop::Unsuitable(format!(
                "{}: {}",
                what(track),
                decided.reasons.join("; ")
            ))));
        }
    }
    // The tracks named for what they are still have the quality the result was taken for.
    let tracks = plan
        .files
        .iter()
        .filter(|f| transfer::has_extension(&f.name, AUDIO_EXTENSIONS))
        .count();
    let mut qualities: Vec<&str> = misnamed.iter().map(|t| family(t.quality)).collect();
    if tracks > misnamed.len()
        && let Some(quality) = quality.as_deref()
    {
        qualities.push(family(quality));
    }
    qualities.sort_unstable();
    qualities.dedup();
    if qualities.len() > 1 {
        let track = misnamed
            .iter()
            .find(|t| family(t.quality) != qualities[0])
            .unwrap_or(first);
        return Ok(Some(Stop::Unsuitable(format!(
            "its tracks aren't all the same format: {}",
            what(track)
        ))));
    }
    Ok(None)
}

/// A quality with its 24-bit kind counted as the same, as a folder's quality is.
fn family(quality: &str) -> &str {
    quality.strip_suffix(" 24bit").unwrap_or(quality)
}

/// The music profile the download was searched for with (else its artist's or song's now), and
/// the quality its result was taken at.
async fn wanted(
    pool: &SqlitePool,
    id: i64,
) -> anyhow::Result<Option<(MusicProfile, Option<String>)>> {
    let row: Option<(Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT coalesce(
                    (SELECT s.music_profile_id FROM searches s WHERE s.id = d.search_id),
                    (SELECT song.music_profile_id FROM wanted_songs song
                     WHERE song.id = d.wanted_song_id)),
                d.decision
         FROM downloads d WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((profile_id, decision)) = row else {
        return Ok(None);
    };
    let profile = match profile_id {
        Some(profile_id) => music_profiles::get(pool, profile_id).await?,
        None => match album_artist(pool, id).await? {
            Some(artist) => music_profiles::for_artist(pool, artist).await?,
            None => None,
        },
    };
    let quality = decision
        .and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok())
        .and_then(|d| d.get("quality")?.as_str().map(str::to_owned));
    Ok(profile.map(|profile| (profile, quality)))
}

/// The wanted artist of the album the download is for.
async fn album_artist(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT al.wanted_artist_id FROM downloads d
         JOIN wanted_albums al ON al.id = d.wanted_album_id WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// The extension a track of ffprobe's format (`container`) and `codec` takes, and its kind as
/// [`crate::soulseek::quality_of`] reads it; none for one a music library doesn't take.
fn content_kind(container: &str, codec: Option<&str>) -> Option<(&'static str, &'static str)> {
    let formats: Vec<&str> = container.split(',').collect();
    let has = |format: &str| formats.contains(&format);
    Some(match codec? {
        "flac" if has("flac") => ("flac", "flac"),
        "flac" if has("ogg") => ("oga", "flac"),
        "mp3" if has("mp3") => ("mp3", "mp3"),
        "aac" if has("mp4") => ("m4a", "m4a"),
        "alac" if has("mp4") => ("m4a", "m4a"),
        "aac" if has("aac") => ("aac", "aac"),
        "vorbis" if has("ogg") => ("ogg", "ogg"),
        "opus" if has("ogg") => ("opus", "opus"),
        "wavpack" if has("wv") => ("wv", "wv"),
        "ape" if has("ape") => ("ape", "ape"),
        pcm if pcm.starts_with("pcm_") && has("wav") => ("wav", "wav"),
        pcm if pcm.starts_with("pcm_") && has("aiff") => ("aiff", "aiff"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_track_for_what_it_is() {
        let mp4 = "mov,mp4,m4a,3gp,3g2,mj2";
        assert_eq!(content_kind("ogg", Some("flac")), Some(("oga", "flac")));
        assert_eq!(content_kind("mp3", Some("mp3")), Some(("mp3", "mp3")));
        assert_eq!(content_kind(mp4, Some("alac")), Some(("m4a", "m4a")));
        assert_eq!(content_kind("wav", Some("pcm_s16le")), Some(("wav", "wav")));
        assert_eq!(content_kind("matroska,webm", Some("flac")), None);
        assert_eq!(content_kind("ogg", None), None);
        assert_eq!(family("FLAC 24bit"), "FLAC");
    }
}
