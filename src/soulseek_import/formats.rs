//! Checking what a Soulseek download's tracks really are before they're imported. A Soulseek
//! result's quality is read from its files' names and what the sharer's client says of them, so
//! a file named `.flac` that is really an MP3, or FLAC in an Ogg container, passes for what its
//! name says. Once downloaded, ffprobe says what each track is. A track whose content isn't what
//! its name says is imported as what it is, named for it, when that still meets the album's or
//! song's music profile and matches the rest of the album; otherwise the download is unsuitable.
//! A FLAC or ALAC track named right whose bit depth makes it another quality than the result
//! was taken at ("FLAC 24bit" that is 16-bit) is checked the same way, and keeps its name; the
//! download is recorded at the quality its tracks really are.

use super::*;
use crate::music_profiles::{self, MusicProfile};
use crate::music_release::MusicRelease;
use crate::probe::{MediaInfo, ProbeError};

/// One track whose content isn't what its name, or the quality its result was taken at, says.
struct Corrected {
    /// Its place in the plan.
    index: usize,
    /// Its name, as downloaded.
    name: String,
    /// What it is ("it's MP3, not FLAC", "it's 16-bit, not FLAC 24bit").
    reason: String,
    /// The extension its content takes, when its name says otherwise; none when its name is
    /// right and only its quality isn't what the result was taken at.
    extension: Option<&'static str>,
    /// Its quality, by Lidarr's names.
    quality: &'static str,
}

/// What [`check`] found, when the download can be imported.
pub(super) struct Checked {
    /// A note for each track renamed for what it is, or recorded at another quality.
    pub(super) notes: Vec<String>,
    /// The quality to record for the download once it's imported, when its tracks proved to
    /// be another than its result was taken at.
    pub(super) quality: Option<String>,
}

/// Checks what each track in `plan` is, and renames in the plan those named for something they
/// aren't, so they're placed as what they are. Returns a note for each renamed or requalified
/// track and the quality the download really is, or why the download is unsuitable (or can't
/// be checked now).
pub(super) async fn check(
    pool: &SqlitePool,
    ffprobe: &Path,
    id: i64,
    plan: &mut Plan,
) -> anyhow::Result<Result<Checked, Stop>> {
    let taken = taken(pool, id).await?;
    let mut corrected = Vec::new();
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
        match judge(index, &file.name, &info, taken.as_deref()) {
            Ok(Some(track)) => corrected.push(track),
            Ok(None) => {}
            Err(stop) => return Ok(Err(stop)),
        }
    }
    if corrected.is_empty() {
        return Ok(Ok(Checked {
            notes: Vec::new(),
            quality: None,
        }));
    }
    if let Some(stop) = unsuitable(pool, id, plan, &corrected, taken.as_deref()).await? {
        return Ok(Err(stop));
    }
    let quality = recorded(plan, &corrected, taken.as_deref());
    let mut notes = Vec::new();
    for track in &corrected {
        let Some(extension) = track.extension else {
            notes.push(format!(
                "{} recorded as {} ({})",
                track.name, track.quality, track.reason
            ));
            continue;
        };
        let renamed = Path::new(&track.name)
            .with_extension(extension)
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
    Ok(Ok(Checked { notes, quality }))
}

/// What the track at `index`, named `name`, really is, as ffprobe read it (`info`), when that
/// isn't what its name says, or (for a lossless track named right whose bit depth ffprobe
/// knows) isn't the quality its result was `taken` at; none when it is.
fn judge(
    index: usize,
    name: &str,
    info: &MediaInfo,
    taken: Option<&str>,
) -> Result<Option<Corrected>, Stop> {
    let stream = info.audio.first();
    let codec = stream.map(|a| a.codec.as_str());
    let container = info.container.as_deref().unwrap_or_default();
    let known_depth = stream.and_then(|a| a.bit_depth);
    let kbps = info.bit_rate.map(|bits| bits / 1000);
    let Some(reason) = album_fix::mismatch(Path::new(name), container, codec) else {
        // Named right: only a FLAC or ALAC track's bit depth can still make it another
        // quality than the sharer said ("FLAC 24bit" that is 16-bit). Unknown, it's taken
        // as it was.
        let (Some(depth), Some(taken)) = (known_depth, taken) else {
            return Ok(None);
        };
        let Some((_, kind @ ("flac" | "m4a"))) = content_kind(container, codec) else {
            return Ok(None);
        };
        if !matches!(codec, Some("flac" | "alac")) {
            return Ok(None);
        }
        let quality = crate::soulseek::quality_of(kind, kbps, Some(depth), None);
        return Ok((quality != taken).then(|| Corrected {
            index,
            name: name.to_owned(),
            reason: format!("it's {depth}-bit, not {taken}"),
            extension: None,
            quality,
        }));
    };
    let Some((extension, kind)) = content_kind(container, codec) else {
        return Err(Stop::Unsuitable(format!(
            "{name} isn't music a library takes ({reason})"
        )));
    };
    // Only a lossless codec has a bit depth, so FLAC 24bit is told from FLAC, and ALAC
    // from AAC in an m4a (counted as 16-bit when ffprobe doesn't say).
    let depth = known_depth.or_else(|| matches!(codec, Some("alac")).then_some(16));
    Ok(Some(Corrected {
        index,
        name: name.to_owned(),
        reason,
        extension: Some(extension),
        quality: crate::soulseek::quality_of(kind, kbps, depth, None),
    }))
}

/// The quality the download's tracks really are, when it isn't the one it was `taken` at: the
/// corrected tracks' (and the others', at the quality taken), the 16-bit kind when some are
/// 24-bit and some aren't. None when it's what it was taken at, or isn't known.
fn recorded(plan: &Plan, corrected: &[Corrected], taken: Option<&str>) -> Option<String> {
    let mut qualities: Vec<&str> = corrected.iter().map(|t| t.quality).collect();
    if audio_tracks(plan) > corrected.len() {
        qualities.push(taken?);
    }
    let quality = qualities
        .iter()
        .find(|q| family(q) == **q)
        .or(qualities.first())?;
    (Some(*quality) != taken).then(|| (*quality).to_owned())
}

/// How many of the plan's files are tracks.
fn audio_tracks(plan: &Plan) -> usize {
    plan.files
        .iter()
        .filter(|f| transfer::has_extension(&f.name, AUDIO_EXTENSIONS))
        .count()
}

/// Records the download as the `quality` its tracks really are.
pub(super) async fn record(pool: &SqlitePool, id: i64, quality: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE downloads SET decision = json_set(decision, '$.quality', ?)
         WHERE id = ? AND json_valid(decision)",
    )
    .bind(quality)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Why the download is unsuitable as its tracks really are: a quality its profile doesn't
/// allow, tracks no longer all of one quality, or no profile to check against.
async fn unsuitable(
    pool: &SqlitePool,
    id: i64,
    plan: &Plan,
    corrected: &[Corrected],
    taken: Option<&str>,
) -> anyhow::Result<Option<Stop>> {
    let first = &corrected[0];
    let what =
        |track: &Corrected| format!("{} is {} ({})", track.name, track.quality, track.reason);
    let Some(profile) = wanted(pool, id).await? else {
        return Ok(Some(Stop::Unsuitable(format!(
            "{}, and there's no music profile to check it against",
            what(first)
        ))));
    };
    for track in corrected {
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
    // The other tracks still have the quality the result was taken for.
    let mut qualities: Vec<&str> = corrected.iter().map(|t| family(t.quality)).collect();
    if audio_tracks(plan) > corrected.len()
        && let Some(quality) = taken
    {
        qualities.push(family(quality));
    }
    qualities.sort_unstable();
    qualities.dedup();
    if qualities.len() > 1 {
        let track = corrected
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

/// The music profile the download was searched for with (else its artist's or song's now).
async fn wanted(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<MusicProfile>> {
    let row: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT coalesce(
                    (SELECT s.music_profile_id FROM searches s WHERE s.id = d.search_id),
                    (SELECT song.music_profile_id FROM wanted_songs song
                     WHERE song.id = d.wanted_song_id))
         FROM downloads d WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(profile_id) = row else {
        return Ok(None);
    };
    let profile = match profile_id {
        Some(profile_id) => music_profiles::get(pool, profile_id).await?,
        None => match album_artist(pool, id).await? {
            Some(artist) => music_profiles::for_artist(pool, artist).await?,
            None => None,
        },
    };
    Ok(profile)
}

/// The quality the download's result was taken at.
async fn taken(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<String>> {
    let decision: Option<Option<String>> =
        sqlx::query_scalar("SELECT decision FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(decision
        .flatten()
        .and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok())
        .and_then(|d| d.get("quality")?.as_str().map(str::to_owned)))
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
