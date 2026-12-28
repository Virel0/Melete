//! Opt in separately from comparison. A partial answer never reaches the library.
use super::*;
use pieria_probe::{AudioProfile, Chroma, Codec, Container, Details, Report};
use totals::{Job, Outcome};

pub(in crate::probe) fn program(file: &Path) -> Option<PathBuf> {
    select(
        file,
        std::env::var_os("MELETE_PIERIA_PROBE").map(PathBuf::from),
        comparison().is_some(),
    )
}

fn select(file: &Path, program: Option<PathBuf>, comparing: bool) -> Option<PathBuf> {
    let program = program?;
    if !program.is_absolute() || comparing {
        return None;
    }
    if file
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["mp4", "m4v", "m4a", "flac", "mkv"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
    {
        Some(program)
    } else {
        Job::Probe.record(Outcome::Bypassed);
        None
    }
}

/// The destination name is only a filter. Read the actual part, even if
/// it has no recognizable extension. Only ffprobe can cause a rejection.
pub(crate) async fn import_video(
    ffprobe: &Path,
    file: &Path,
    name: &Path,
    fits: impl FnOnce(&MediaInfo) -> bool,
) -> Result<MediaInfo, ProbeError> {
    let program = std::env::var_os("MELETE_PIERIA_IMPORT").map(PathBuf::from);
    let Some(program) = program.filter(|path| {
        path.is_absolute()
            && comparison().is_none()
            && name
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4") || e.eq_ignore_ascii_case("m4v"))
    }) else {
        return probe(ffprobe, file).await;
    };
    let inspect = async {
        let report = source::staged_report(&program, file)
            .await
            .and_then(|(bytes, size)| with_rate(accept_for(&bytes, Use::Import)?, size));
        if let Ok(candidate) = report
            && candidate.info.video.len() == 1
            && fits(&candidate.info)
        {
            return Ok(candidate.info);
        }
        probe(ffprobe, file).await
    };
    tokio::time::timeout(PROBE_TIMEOUT, inspect)
        .await
        .map_err(|_| ProbeError::TimedOut)?
}

pub(in crate::probe) async fn prefer(
    program: &Path,
    file: &Path,
    fallback: impl Future<Output = Result<Probed, ProbeError>>,
) -> Result<Probed, ProbeError> {
    let probe = async {
        crate::library::health::opens(file)
            .await
            .map_err(ProbeError::Unreadable)?;
        let inspect = async {
            let source = source::library_file(file).await?;
            let bytes = source::probe_source(program, source.as_ref()).await?;
            checked_library(&bytes, source.as_ref()).await
        };
        let answer = tokio::time::timeout(Duration::from_secs(5), inspect)
            .await
            .unwrap_or(Err(Failure::TimedOut));
        Job::Probe.record(
            answer
                .as_ref()
                .map_or_else(|&failure| failure.into(), |_| Outcome::Used),
        );
        match answer {
            Ok(result) => Ok(result),
            Err(reason) => {
                tracing::debug!(?reason, "falling back to ffprobe");
                fallback.await
            }
        }
    };
    tokio::time::timeout(PROBE_TIMEOUT, probe)
        .await
        .map_err(|_| ProbeError::TimedOut)?
}

/// Whether ffprobe would read the track's tags the same way. Pieria prefers MP4's extended
/// language ("en-US", where ffprobe gives "eng") and gives a track its name, which ffprobe
/// leaves out: stored, either would change which track a viewer gets.
fn tagged_alike(s: &pieria_probe::Stream, matroska: bool) -> bool {
    // A Matroska title can distinguish a dub or commentary from the main
    // mix, or a signs-only translation from the full captions.
    s.title.as_deref().is_none_or(|name| {
        name.is_empty()
            || (matroska
                && matches!(s.details, Details::Subtitle(_) | Details::Audio(_))
                && name.len() <= 256
                && !name.chars().any(char::is_control))
    }) && s
        .language
        .as_deref()
        .is_none_or(|l| l.len() == 3 && l.bytes().all(|b| b.is_ascii_lowercase()))
}

/// A single lossless stream on its own sample clock. Only admit the
/// tested front pair or mono centre. Earlier helpers did not read the
/// ALAC cookie and cannot establish the speaker mask.
fn lossless(s: &pieria_probe::Stream) -> bool {
    use pieria_probe::speakers::{C, L, R};
    let Details::Audio(a) = &s.details else {
        return false;
    };
    let (Some(rate), Some(ns)) = (a.sample_rate, s.duration_ns) else {
        return false;
    };
    // For lossless streams the reported time must end on a whole
    // sample. The report truncates the sample clock to nanoseconds.
    let samples = (u128::from(ns) * u128::from(rate)).div_ceil(1_000_000_000);
    matches!(rate, 44100 | 48000 | 88200 | 96000 | 176400 | 192000)
        && samples * 1_000_000_000 / u128::from(rate) == u128::from(ns)
        && matches!(a.bit_depth, Some(16 | 24))
        && a.encoder_delay.is_none()
        && a.profile.is_none()
        && !s.forced
        && match a.channels {
            Some(1) => a.speakers == Some(C),
            Some(2) => a.speakers == Some(L | R),
            _ => false,
        }
}

/// A three-letter code alone cannot tell us which MP4 language tag won.
/// Check the reported container even when the filename suggests another one.
async fn checked_library(
    bytes: &[u8],
    file: &dyn crate::media_source::MediaSource,
) -> Result<Probed, Failure> {
    let result = library(bytes, file.size())?;
    if result.info.container.as_deref() == Some(adapter::container_name(Container::Mp4)) {
        source::language::check(file).await?;
    }
    Ok(result)
}

fn library(bytes: &[u8], size: u64) -> Result<Probed, Failure> {
    with_rate(accept(bytes)?, size)
}

/// ffprobe calculates the overall rate using the container duration
/// rounded to microseconds. Preserve it even for a fractional sample clock.
fn with_rate(mut result: Probed, size: u64) -> Result<Probed, Failure> {
    let lossless_audio = result.info.video.is_empty()
        && matches!(result.info.audio.as_slice(), [a] if matches!(a.codec.as_str(), "alac" | "flac"));
    let hevc_movie = result.info.container.as_deref()
        == Some(adapter::container_name(Container::Mp4))
        && matches!(result.info.video.as_slice(), [v] if v.codec == "hevc");
    if lossless_audio || hevc_movie {
        let seconds = result.info.duration_seconds.ok_or(Failure::Invalid)?;
        let micros = (seconds * 1_000_000.).round() as u64;
        let rate = (u128::from(size) * 8_000_000)
            .checked_div(u128::from(micros))
            .and_then(|n| i64::try_from(n).ok())
            .filter(|&r| r > 0)
            .ok_or(Failure::Invalid)?;
        result.info.bit_rate = Some(rate);
    }
    Ok(result)
}

/// Sound and text can be interleaved. Preserve the original stream indexes
/// and require one consistent segment clock across all sound and picture tracks.
fn matroska(raw: &Report) -> bool {
    const MAX_AUDIO: usize = 2;
    const MAX_CAPTIONS: usize = 16;
    let [video, rest @ ..] = raw.streams.as_slice() else {
        return false;
    };
    if rest.len() > MAX_AUDIO + MAX_CAPTIONS
        || video.forced
        || !matches!(video.codec, Codec::H264 | Codec::Hevc)
    {
        return false;
    }
    let Some(v) = video.duration_ns else {
        return false;
    };
    let (mut earliest, mut latest) = (v, v);
    let mut audio = 0;
    let mut captions = 0;
    for (i, track) in raw.streams.iter().enumerate() {
        let Some(t) = track.duration_ns else {
            return false;
        };
        if t == 0
            || !t.is_multiple_of(1_000_000)
            || track.id == 0
            || raw.streams[..i].iter().any(|s| s.id == track.id)
        {
            return false;
        }
        match &track.details {
            Details::Video(_) if i == 0 => {}
            Details::Audio(_) if matroska_audio(track) => {
                audio += 1;
                earliest = earliest.min(t);
                latest = latest.max(t);
            }
            Details::Subtitle(_) if matches!(track.codec, Codec::SubRip | Codec::Ass) && t <= v => {
                captions += 1;
            }
            _ => return false,
        }
    }
    (1..=MAX_AUDIO).contains(&audio)
        && captions <= MAX_CAPTIONS
        && latest - earliest <= 50_000_000
        && Some(latest) == raw.duration_ns
}

fn matroska_audio(audio: &pieria_probe::Stream) -> bool {
    use pieria_probe::speakers::{C, L, R, from_aac};
    let Details::Audio(sound) = &audio.details else {
        return false;
    };
    matches!(audio.codec, Codec::Aac | Codec::Ac3 | Codec::Flac)
        && !audio.forced
        && sound.sample_rate == Some(48000)
        && sound.encoder_delay.is_none()
        && match sound.channels {
            Some(1) => sound.speakers == Some(C),
            Some(2) => sound.speakers == Some(L | R),
            // The same surround pair means back for AAC, side for AC-3.
            // Both FLAC layouts can report that mask, so keep them on ffprobe.
            Some(6) if matches!(audio.codec, Codec::Aac | Codec::Ac3) => {
                sound.speakers == from_aac(6)
            }
            Some(8) if audio.codec == Codec::Aac => sound.speakers == from_aac(12),
            _ => false,
        }
}

/// HEVC profile names alone do not identify the bit depth or transfer.
/// For HDR require matching Main 10, BT.2020 and PQ or HLG signalling.
fn picture(codec: &Codec, v: &pieria_probe::Video) -> bool {
    use pieria_probe::Hdr;
    if *codec == Codec::H264 {
        return v.bit_depth == Some(8) && v.hdr.is_none();
    }
    if *codec != Codec::Hevc
        || !matches!(
            (v.profile, v.profile_name, v.bit_depth),
            (Some(1), Some("Main"), Some(8)) | (Some(2), Some("Main 10"), Some(10))
        )
    {
        return false;
    }
    match (v.hdr, v.colour) {
        (None, colour) => colour.is_none_or(|c| !matches!(c.transfer, 16 | 18)),
        (Some(hdr), Some(c)) => {
            v.bit_depth == Some(10)
                && c.primaries == 9
                && c.matrix == 9
                && c.full_range == Some(false)
                && matches!((hdr, c.transfer), (Hdr::Pq, 16) | (Hdr::Hlg, 18))
        }
        _ => false,
    }
}

/// The common checks below validate the HEVC profile, colour and AAC
/// layout. Require a progressive picture and distinct tracks on the same
/// timeline. A helper reporting an audio delay needs the reference probe.
fn hevc_mp4(streams: &[pieria_probe::Stream]) -> bool {
    let [video, rest @ ..] = streams else {
        return false;
    };
    if video.codec != Codec::Hevc
        || video.id == 0
        || video.forced
        || !matches!(&video.details, Details::Video(v) if v.interlaced == Some(false))
    {
        return false;
    }
    match rest {
        [] => true,
        [a] => {
            a.codec == Codec::Aac
                && a.id != 0
                && a.id != video.id
                && !a.forced
                && matches!(&a.details, Details::Audio(sound) if sound.encoder_delay.is_none())
        }
        _ => false,
    }
}

fn accept(bytes: &[u8]) -> Result<Probed, Failure> {
    accept_for(bytes, Use::Library)
}

enum Use {
    Library,
    Import,
}

fn accept_for(bytes: &[u8], purpose: Use) -> Result<Probed, Failure> {
    let raw: Report = serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)?;
    // A staged part can have an MP4 destination even when its bytes are
    // Matroska. Keep the broader library checks out of import decisions.
    if (matches!(purpose, Use::Import) && raw.container != Container::Mp4)
        || raw.schema != pieria_probe::SCHEMA
        || !raw.chapters.is_empty()
        || !raw.attachments.is_empty()
        || raw.start_ns != Some(0)
        || raw.duration_ns.is_none_or(|d| d < 1000)
        || raw.bit_rate.is_none_or(|r| r == 0)
        || (raw.container != Container::Matroska
            && !raw.streams.iter().all(|s| s.duration_ns == raw.duration_ns))
        || !raw
            .streams
            .iter()
            .all(|s| tagged_alike(s, raw.container == Container::Matroska))
    {
        return Err(Failure::Unsupported);
    }

    // Admit only the tested stream combinations. No dropped tracks or inferred clocks.
    let supported = match (raw.container, raw.streams.as_slice()) {
        (Container::Matroska, _) => matroska(&raw),
        (Container::Flac, [a]) => a.codec == Codec::Flac,
        (Container::Mp4, tracks) if hevc_mp4(tracks) => true,
        (Container::Mp4, [s]) => matches!(s.codec, Codec::H264 | Codec::Aac | Codec::Alac),
        (Container::Mp4, [v, a]) => v.codec == Codec::H264 && a.codec == Codec::Aac,
        _ => false,
    };
    if !supported
        || !raw.streams.iter().all(|s| match (&s.codec, &s.details) {
            (Codec::H264 | Codec::Hevc, Details::Video(v)) => {
                v.width > 0
                    && v.height > 0
                    && picture(&s.codec, v)
                    && v.chroma == Some(Chroma::Yuv420)
                    && !v.hdr10_plus
                    && v.dolby_vision.is_none()
                    && !v.parameter_sets_in_stream_only
                    && v.profile_name.is_some()
                    && matches!(v.average_frame_rate, Some((1.., 1..)))
                    && v.average_frame_rate == v.frame_rate
            }
            (Codec::SubRip | Codec::Ass, Details::Subtitle(caption)) => caption.text,
            (Codec::Ac3, Details::Audio(a)) => {
                a.profile.is_none() && a.bit_depth.is_none() && a.atmos == Some(false)
            }
            (Codec::Alac, _) => lossless(s),
            (Codec::Flac, Details::Audio(a)) if !matches!(a.sample_rate, Some(44100 | 48000)) => {
                lossless(s)
            }
            (Codec::Aac | Codec::Flac, Details::Audio(a)) => {
                matches!(a.sample_rate, Some(44100 | 48000))
                    && (raw.container == Container::Matroska || matches!(a.channels, Some(1 | 2)))
                    && if s.codec == Codec::Aac {
                        a.profile == Some(AudioProfile::AacLc) && a.bit_depth.is_none()
                    } else {
                        matches!(a.bit_depth, Some(16 | 24))
                    }
            }
            _ => false,
        })
    {
        return Err(Failure::Unsupported);
    }
    let result = adapter::decode(&raw).map_err(|_| Failure::Invalid)?;
    if result
        .info
        .audio
        .iter()
        .any(|a| match a.channel_layout.as_deref() {
            Some("mono" | "stereo") => false,
            Some("5.1" | "5.1(side)" | "7.1") => raw.container != Container::Matroska,
            _ => true,
        })
    {
        return Err(Failure::Unsupported);
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
