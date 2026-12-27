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
            ["mp4", "m4v", "m4a", "flac"]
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
            .and_then(|bytes| accept(&bytes));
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
        let answer = source::report(program, file, Duration::from_secs(5))
            .await
            .and_then(|bytes| accept(&bytes));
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
fn tagged_alike(s: &pieria_probe::Stream) -> bool {
    s.title.as_deref().is_none_or(str::is_empty)
        && s.language
            .as_deref()
            .is_none_or(|l| l.len() == 3 && l.bytes().all(|b| b.is_ascii_lowercase()))
}

fn accept(bytes: &[u8]) -> Result<Probed, Failure> {
    let raw: Report = serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)?;
    if raw.schema != pieria_probe::SCHEMA
        || !raw.chapters.is_empty()
        || !raw.attachments.is_empty()
        || raw.start_ns != Some(0)
        || raw.duration_ns.is_none_or(|d| d < 1000)
        || raw.bit_rate.is_none_or(|r| r == 0)
        || !raw.streams.iter().all(|s| s.duration_ns == raw.duration_ns)
        || !raw.streams.iter().all(tagged_alike)
    {
        return Err(Failure::Unsupported);
    }

    // Admit only the tested stream combinations. No dropped tracks or inferred clocks.
    let supported = match (raw.container, raw.streams.as_slice()) {
        (Container::Flac, [a]) => a.codec == Codec::Flac,
        (Container::Mp4, [s]) => matches!(s.codec, Codec::H264 | Codec::Aac),
        (Container::Mp4, [v, a]) => v.codec == Codec::H264 && a.codec == Codec::Aac,
        _ => false,
    };
    if !supported
        || !raw.streams.iter().all(|s| match (&s.codec, &s.details) {
            (Codec::H264, Details::Video(v)) => {
                v.width > 0
                    && v.height > 0
                    && v.bit_depth == Some(8)
                    && v.chroma == Some(Chroma::Yuv420)
                    && v.hdr.is_none()
                    && !v.hdr10_plus
                    && v.dolby_vision.is_none()
                    && !v.parameter_sets_in_stream_only
                    && v.profile_name.is_some()
                    && matches!(v.average_frame_rate, Some((1.., 1..)))
                    && v.average_frame_rate == v.frame_rate
            }
            (Codec::Aac | Codec::Flac, Details::Audio(a)) => {
                matches!(a.sample_rate, Some(44100 | 48000))
                    && matches!(a.channels, Some(1 | 2))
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
        .any(|a| !matches!(a.channel_layout.as_deref(), Some("mono" | "stereo")))
    {
        return Err(Failure::Unsupported);
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
