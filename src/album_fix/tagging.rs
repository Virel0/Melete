//! Tagging a track: the wanted names and ids where its tags lack them, and its ReplayGain,
//! written to a hidden copy beside it which then takes its place.

use super::*;

pub(super) fn duration(path: &Path) -> Option<f64> {
    let file = open(path).ok()?;
    let seconds = file.properties().duration().as_secs_f64();
    (seconds > 0.0).then_some(seconds)
}

pub(super) fn open(path: &Path) -> Result<lofty::file::TaggedFile, String> {
    crate::library::tags::open(path)
}

/// Tags one track this import placed with `writes`, as the kind of file ffprobe says it is: the
/// tag reader must have opened it as that kind, so a tag of the wrong kind is never written.
/// Returns how to name it among the tracks that couldn't be tagged ("02.flac (it's Ogg FLAC, not
/// FLAC)"), none when it was tagged; fails only when the library can't be written.
pub(super) async fn tag_track(
    tools: &sound::Tools,
    track: &Path,
    download: i64,
    writes: Writes,
) -> Result<Option<String>, String> {
    let info = match crate::probe::probe(&tools.ffprobe, track).await {
        Ok(info) => info,
        Err(err) => {
            tracing::warn!(file = %track.display(), error = %err, "couldn't tell what a track is");
            return Ok(Some(file_name(track)));
        }
    };
    let codec = info.audio.first().map(|a| a.codec.as_str());
    let container = info.container.as_deref().unwrap_or_default();
    let untagged = || match mismatch(track, container, codec) {
        Some(reason) => format!("{} ({reason})", file_name(track)),
        None => file_name(track),
    };
    let Some(kind) = tag_type(container, codec) else {
        tracing::warn!(file = %track.display(), container, ?codec, "no tags for this kind of file");
        return Ok(Some(untagged()));
    };
    let (path, temp) = (track.to_path_buf(), temporary(track, download));
    let retagged = tokio::task::spawn_blocking(move || retag(&path, &temp, kind, &writes))
        .await
        .map_err(|err| format!("a tagging task failed: {err}"))?;
    match retagged {
        Ok(_) => Ok(None),
        Err(Retag::Tags(why)) => {
            tracing::warn!(file = %track.display(), error = why, "couldn't tag a track");
            Ok(Some(untagged()))
        }
        Err(Retag::Library(err)) => Err(format!("tagging {}: {err}", track.display())),
    }
}

/// The kind of file the tag reader tags content of ffprobe's format (`container`) and `codec`
/// as; none for content it can't tag, such as FLAC in an Ogg container.
pub(super) fn tag_type(container: &str, codec: Option<&str>) -> Option<FileType> {
    let formats: Vec<&str> = container.split(',').collect();
    let has = |format: &str| formats.contains(&format);
    Some(match codec {
        _ if has("flac") => FileType::Flac,
        _ if has("mp3") => FileType::Mpeg,
        _ if has("aac") => FileType::Aac,
        _ if has("mp4") => FileType::Mp4,
        _ if has("wav") => FileType::Wav,
        _ if has("aiff") => FileType::Aiff,
        _ if has("wv") => FileType::WavPack,
        _ if has("ape") => FileType::Ape,
        _ if has("mpc") || has("mpc8") => FileType::Mpc,
        Some("opus") if has("ogg") => FileType::Opus,
        Some("vorbis") if has("ogg") => FileType::Vorbis,
        Some("speex") if has("ogg") => FileType::Speex,
        _ => return None,
    })
}

/// What a file is, when that isn't what its name says ("it's Ogg FLAC, not FLAC"), from its
/// container (ffprobe's format name) and codec. None when the file is what its name says, or the
/// name says nothing, so a damaged file isn't mistaken for an unusual container.
pub(crate) fn mismatch(track: &Path, container: &str, codec: Option<&str>) -> Option<String> {
    let extension = track.extension()?.to_str()?.to_ascii_lowercase();
    let named = match extension.as_str() {
        "flac" => "flac",
        "mp3" => "mp3",
        "ogg" | "oga" | "opus" => "ogg",
        "m4a" | "m4b" | "mp4" => "mp4",
        "aac" => "aac",
        "wav" => "wav",
        "aif" | "aiff" => "aiff",
        "wv" => "wv",
        "ape" => "ape",
        "wma" => "asf",
        "mka" => "matroska",
        _ => return None,
    };
    if container.split(',').any(|format| format == named) {
        return None;
    }
    let container = container.split(',').next().unwrap_or(container);
    let container = match container {
        "ogg" => "Ogg".to_owned(),
        "mov" | "mp4" => "MP4".to_owned(),
        "matroska" => "Matroska".to_owned(),
        other => other.to_uppercase(),
    };
    let codec = codec.map(|codec| match codec {
        "opus" => "Opus".to_owned(),
        "vorbis" => "Vorbis".to_owned(),
        "wavpack" => "WavPack".to_owned(),
        pcm if pcm.starts_with("pcm_") => "PCM".to_owned(),
        other => other.to_uppercase(),
    });
    let what = match codec {
        Some(codec) if codec != container => format!("{container} {codec}"),
        _ => container,
    };
    Some(format!("it's {what}, not {}", extension.to_uppercase()))
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The hidden copy a track is tagged as, beside it.
pub(super) fn temporary(track: &Path, download: i64) -> PathBuf {
    track.with_file_name(format!(".{}.{download}.melete-fix", file_name(track)))
}

/// What [`retag`] writes.
pub(super) struct Writes {
    /// Written only where the tag has no value.
    pub(super) fill: Vec<(ItemKey, String)>,
    /// Always written.
    pub(super) set: Vec<(ItemKey, String)>,
    /// Taken out, before the rest is written.
    pub(super) clear: Vec<ItemKey>,
}

/// The wanted album's names and ids, and the track's and album's ReplayGain when measured. A
/// track without its own gain gets no album gain either: a player would apply it alone.
pub(super) fn writes(wanted: &Wanted, track: Option<Loudness>, album: Option<Loudness>) -> Writes {
    let mut set = Vec::new();
    if let Some(track) = track {
        set.push((ItemKey::ReplayGainTrackGain, gain(track)));
        set.push((ItemKey::ReplayGainTrackPeak, peak(track)));
    }
    if let (Some(album), Some(_)) = (album, track) {
        set.push((ItemKey::ReplayGainAlbumGain, gain(album)));
        set.push((ItemKey::ReplayGainAlbumPeak, peak(album)));
    }
    Writes {
        fill: vec![
            (ItemKey::AlbumTitle, wanted.title.clone()),
            (ItemKey::AlbumArtist, wanted.artist.clone()),
            (
                ItemKey::MusicBrainzReleaseGroupId,
                wanted.mb_release_group_id.clone(),
            ),
            (
                ItemKey::MusicBrainzReleaseArtistId,
                wanted.mb_artist_id.clone(),
            ),
        ],
        set,
        clear: Vec::new(),
    }
}

#[derive(Debug)]
pub(super) enum Retag {
    /// Writing to the library failed.
    Library(std::io::Error),
    /// The file's tags couldn't be read or written; it's left as it came.
    Tags(String),
}

/// Writes `writes` into `path`'s tags by way of `temp`, as a file of kind `kind`. Returns
/// whether anything changed.
pub(super) fn retag(
    path: &Path,
    temp: &Path,
    kind: FileType,
    writes: &Writes,
) -> Result<bool, Retag> {
    copy_to(path, temp).map_err(Retag::Library)?;
    let result = edit(temp, kind, writes);
    if !matches!(result, Ok(true)) {
        let _ = std::fs::remove_file(temp);
        return result.map_err(Retag::Tags);
    }
    let done = (|| {
        std::fs::File::open(temp)?.sync_all()?;
        std::fs::set_permissions(temp, std::fs::Permissions::from_mode(0o664))?;
        // Replaces only the file this import just placed.
        std::fs::rename(temp, path)
    })();
    if let Err(err) = done {
        let _ = std::fs::remove_file(temp);
        return Err(Retag::Library(err));
    }
    Ok(true)
}

/// A fresh copy of `path` at `temp`, never written through a link.
pub(super) fn copy_to(path: &Path, temp: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(temp) {
        Ok(_) => std::fs::remove_file(temp)?,
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let mut from = std::fs::File::open(path)?;
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(temp)?;
    std::io::copy(&mut from, &mut to)?;
    to.sync_all()
}

/// Edits the tag a scan reads (the file's main one, else the first it has, else a new main
/// one), saving only when something changed. Only a file the tag reader opens as `kind`, what
/// its content is, is written to.
pub(super) fn edit(path: &Path, kind: FileType, writes: &Writes) -> Result<bool, String> {
    let mut file = open(path)?;
    if file.file_type() != kind {
        return Err(format!(
            "the tag reader takes it for {:?}, but it's {kind:?}",
            file.file_type()
        ));
    }
    if file.primary_tag().is_none() && file.first_tag().is_none() {
        file.insert_tag(Tag::new(file.primary_tag_type()));
    }
    let tag = match file.primary_tag().is_some() {
        true => file.primary_tag_mut(),
        false => file.first_tag_mut(),
    }
    .ok_or("no tag to write")?;
    let mut changed = false;
    for key in &writes.clear {
        if tag.get(*key).is_some() {
            tag.remove_key(*key);
            changed = true;
        }
    }
    for (key, value) in &writes.fill {
        if tag.get_string(*key).is_none_or(|v| v.trim().is_empty()) {
            changed |= tag.insert_text(*key, value.clone());
        }
    }
    for (key, value) in &writes.set {
        if tag.get_string(*key) != Some(value.as_str()) {
            changed |= tag.insert_text(*key, value.clone());
        }
    }
    if changed {
        tag.save_to_path(path, WriteOptions::default())
            .map_err(|err| err.to_string())?;
    }
    Ok(changed)
}
