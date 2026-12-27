//! An import can act on a title and author. Require a checked tag area
//! and a single audio presentation before returning either.
use super::*;
use pieria_probe::{AudioProfile, Codec, Container, Details, Report, speakers};

type Book = (Probed, Tags);

#[derive(Clone, Copy)]
pub(in crate::probe) enum Kind {
    Flac,
    Mp4,
}

pub(in crate::probe) fn program(name: &Path) -> Option<(PathBuf, Kind)> {
    let program = PathBuf::from(std::env::var_os("MELETE_PIERIA_BOOKS")?);
    if !program.is_absolute() || comparison().is_some() {
        return None;
    }
    let ext = name.extension()?.to_str()?;
    let kind = match ext.to_ascii_lowercase().as_str() {
        "m4b" | "m4a" => Kind::Mp4,
        "flac" => Kind::Flac,
        _ => return None,
    };
    Some((program, kind))
}

/// Whether `file` is a link in the library, given by its own name: a scan follows those that
/// stay inside the library, and the helper's reader follows none, so they're ffprobe's. A
/// staged part goes by another name than its own, and is never followed.
pub(in crate::probe) async fn library_link(file: &Path, name: &Path) -> bool {
    file == name
        && tokio::time::timeout(Duration::from_secs(5), tokio::fs::symlink_metadata(file))
            .await
            .is_ok_and(|read| read.is_ok_and(|meta| meta.is_symlink()))
}

pub(in crate::probe) async fn prefer(
    program: &Path,
    file: &Path,
    kind: Kind,
    fallback: impl Future<Output = Result<Book, ProbeError>>,
) -> Result<Book, ProbeError> {
    let read = async {
        let source = crate::media_source::local(file)
            .await
            .map_err(|_| ProbeError::Unreadable("cannot open audiobook".into()))?;
        let mut cmd = Command::new(program);
        cmd.arg("book-source");
        let answer = source::invoke(cmd, source.as_ref(), MAX_REPORT);
        if let Ok(Ok(bytes)) = tokio::time::timeout(Duration::from_secs(5), answer).await
            && let Some(book) = accept(&bytes, kind)
        {
            return Ok(book);
        }
        fallback.await
    };
    tokio::time::timeout(PROBE_TIMEOUT, read)
        .await
        .map_err(|_| ProbeError::TimedOut)?
}

fn accept(bytes: &[u8], kind: Kind) -> Option<Book> {
    const STEREO: u32 = speakers::L | speakers::R;
    let raw: Report = serde_json::from_slice(bytes).ok()?;
    let duration = raw.duration_ns?;
    let (track, rest) = raw.streams.split_first()?;
    let Details::Audio(sound) = &track.details else {
        return None;
    };
    if raw.start_ns != Some(0)
        || duration < 1_000_000
        || !raw.attachments.is_empty()
        || raw.bit_rate? == 0
        || track.duration_ns != Some(duration)
        || track.forced
        || sound.encoder_delay.is_some()
        || !matches!(sound.sample_rate, Some(44100 | 48000))
        || !matches!(
            (sound.channels, sound.speakers),
            (Some(1), Some(speakers::C)) | (Some(2), Some(STEREO))
        )
    {
        return None;
    }
    let chapters = &raw.chapters;
    match (kind, raw.container, &track.codec) {
        (Kind::Flac, Container::Flac, Codec::Flac)
            if chapters.is_empty()
                && rest.is_empty()
                && matches!(sound.bit_depth, Some(16 | 24)) => {}
        (Kind::Mp4, Container::Mp4, Codec::Aac)
            if sound.profile == Some(AudioProfile::AacLc) && sound.bit_depth.is_none() =>
        {
            if !chapters.is_empty() {
                let [text] = rest else { return None };
                if text.codec != Codec::MovText
                    || !matches!(text.details, Details::Other)
                    || text.duration_ns != Some(duration)
                    || !complete(&raw, duration)
                {
                    return None;
                }
            } else if !rest.is_empty() {
                return None;
            }
        }
        _ => return None,
    }
    let result = adapter::decode(&raw).ok()?;
    if result.chapters.as_ref()?.len() != chapters.len() {
        return None;
    }
    let tags: Tags = raw
        .tags
        .into_iter()
        .map(|(k, v)| (k, v.trim().to_owned()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    if !(tags.contains_key("album") || tags.contains_key("title"))
        || !(tags.contains_key("artist") || tags.contains_key("album_artist"))
    {
        return None;
    }
    Some((result, tags))
}

fn complete(raw: &Report, duration: u64) -> bool {
    let mut next = 0;
    for chapter in &raw.chapters {
        let Some(end) = chapter.end_ns else {
            return false;
        };
        if chapter.start_ns != next
            || end <= next
            || !end.is_multiple_of(1_000_000)
            || chapter
                .title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
        {
            return false;
        }
        next = end;
    }
    next == duration
}

#[cfg(test)]
mod tests;
