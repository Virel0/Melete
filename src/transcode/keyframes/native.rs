//! Opt-in copy indexes. A comparison must always see an independent ffprobe answer.
use super::*;
use crate::probe::pieria::{Failure, MAX_REPORT, source};
use pieria_probe::{Codec, Container, Details, KeyframeList, Report};
use tokio::sync::Semaphore;

/// Use an absolute helper only for eligible files outside comparison mode.
pub(super) fn program(file: &Path) -> Option<PathBuf> {
    let executable = std::env::var_os("MELETE_PIERIA_COPY_INDEX").map(PathBuf::from)?;
    let comparing =
        std::env::var_os("MELETE_PIERIA_KEYFRAMES").is_some_and(|p| Path::new(&p).is_absolute());
    choose(file, executable, comparing)
}

fn choose(file: &Path, executable: PathBuf, comparing: bool) -> Option<PathBuf> {
    let extension = file.extension()?.to_str()?;
    (executable.is_absolute()
        && !comparing
        && (extension.eq_ignore_ascii_case("mp4") || extension.eq_ignore_ascii_case("m4v")))
    .then_some(executable)
}

/// Let ffprobe decide if the optional index is unavailable or ambiguous.
pub(super) async fn preferred(
    program: &Path,
    ffprobe: &Path,
    file: &Path,
    video: i64,
    duration: f64,
) -> anyhow::Result<Keyframes> {
    // Never queue players behind other optional readers. Limit the extra wait
    // before falling back and release the permit before spawning ffprobe.
    static READERS: Semaphore = Semaphore::const_new(2);
    if let Ok(slot) = READERS.try_acquire() {
        let started = Instant::now();
        let attempt = read(program, file, video, duration);
        let result = tokio::time::timeout(Duration::from_secs(5), attempt)
            .await
            .unwrap_or(Err(Failure::TimedOut));
        drop(slot);
        let pieria_ms = started.elapsed().as_millis() as u64;
        match result {
            Ok(found) => {
                tracing::debug!(pieria_ms, "Pieria supplied the copy index");
                return Ok(found);
            }
            Err(reason) => tracing::debug!(pieria_ms, ?reason, "Using ffprobe for the copy index"),
        }
    }
    reference(ffprobe, file, video, duration).await
}

async fn read(
    program: &Path,
    file: &Path,
    video: i64,
    duration: f64,
) -> Result<Keyframes, Failure> {
    let local = crate::media_source::local(file)
        .await
        .map_err(|_| Failure::Read)?;
    let mut probe = Command::new(program);
    probe.arg("probe-source");
    let bytes = source::invoke(probe, local.as_ref(), MAX_REPORT).await?;
    let report = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
    track(&report, video, duration)?;
    let mut index = Command::new(program);
    index.arg("keyframes-source").arg(video.to_string());
    let bytes = source::invoke(index, local.as_ref(), comparison::MAX_INDEX).await?;
    let list = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
    pieria_copy_index(&report, list, video, duration)
}

// ffmpeg's seek adjustment takes every video stream into account. A single
// stream index cannot establish the adjustment for a multi-video file.
fn track(report: &Report, video: i64, duration: f64) -> Result<&pieria_probe::Video, Failure> {
    let index = usize::try_from(video).map_err(|_| Failure::Invalid)?;
    let stream = report.streams.get(index).ok_or(Failure::Invalid)?;
    let Details::Video(v) = &stream.details else {
        return Err(Failure::Unsupported);
    };
    let ns = stream.duration_ns.ok_or(Failure::Unsupported)?;
    if report.schema != pieria_probe::SCHEMA
        || report.container != Container::Mp4
        || report.start_ns != Some(0)
        || report.duration_ns.is_none_or(|n| n == 0)
        || ns == 0
        || !report.attachments.is_empty()
        || !report
            .streams
            .iter()
            .enumerate()
            .all(|(i, s)| s.index == i && (i == index || matches!(s.details, Details::Audio(_))))
        || !matches!(stream.codec, Codec::H264 | Codec::Hevc)
        || v.interlaced != Some(false)
        || v.parameter_sets_in_stream_only
        || v.dolby_vision.is_some()
        || !matches!(v.frame_rate, Some((1.., 1..)))
        || !matches!(v.reorder_frames, Some(0..=16))
        || !duration.is_finite()
        || duration <= 0.
        || duration > 24. * 3600.
        || ns.saturating_add(500) / 1000 != (duration * 1e6).round() as u64
    {
        return Err(Failure::Unsupported);
    }
    Ok(v)
}

fn pieria_copy_index(
    report: &Report,
    mut list: KeyframeList,
    video: i64,
    duration: f64,
) -> Result<Keyframes, Failure> {
    let v = track(report, video, duration)?;
    if list.start_ns != report.start_ns
        || list.frame_rate != v.frame_rate
        || list.reorder_frames != v.reorder_frames
        || list.keyframes.first().is_none_or(|k| k.pts_ns != 0)
    {
        return Err(Failure::Invalid);
    }
    let step = (SEGMENT_SECONDS * 1e9) as i64;
    let end = (duration * 1e9).round() as i64;
    let mut previous = None;
    for frame in &mut list.keyframes {
        let pts = frame.pts_ns;
        let dts = frame.dts_ns.ok_or(Failure::Unsupported)?;
        // A seek by decode time must pick the same keyframe as a walk by
        // presentation time, including when a sync sample lies on a cut.
        // Another sync sample within the seek adjustment could skip a cut.
        if !(0..end).contains(&pts)
            || dts > pts
            || dts < -step
            || (dts == pts) != (v.reorder_frames == Some(0))
            || previous.is_some_and(|prior| dts <= prior + 1_000_000)
            || (pts > 0 && (pts - 1) / step != (dts - 1) / step)
        {
            return Err(Failure::Unsupported);
        }
        // Match ffprobe's six-place cut and audio-drop thresholds. Round only
        // the copy planner's private list, never the timestamps used by a muxer.
        let rounded = |ns: i64| ((ns + 500) / 1000) * 1000;
        if pts > 0 && (pts - 1) / step != (rounded(pts) - 1) / step {
            return Err(Failure::Unsupported);
        }
        frame.pts_ns = rounded(pts);
        if dts > 0 {
            frame.dts_ns = Some(rounded(dts));
        }
        previous = Some(pts);
    }
    comparison::select(list, video, duration)
}

#[cfg(test)]
mod tests;
