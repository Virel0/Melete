//! Compare the segment boundaries a player would get. Leave the cached answer alone.
use super::*;
use crate::probe::pieria::{Failure, source};
use pieria_probe::KeyframeList;
use tokio::sync::Semaphore;

/// Maximum command output for an index.
pub(super) const MAX_INDEX: u64 = 16 * 1024 * 1024;

/// An index can require reading the whole file. Allow only one such comparison at a
/// time and never make a player wait for it. A busy observer simply skips the sample.
pub(crate) fn compare_keyframes(
    file: &Path,
    stream: i64,
    duration: f64,
    reference: &Arc<Keyframes>,
) {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let Some(program) = std::env::var_os("MELETE_PIERIA_KEYFRAMES")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return;
    };
    let Ok(slot) = SLOT.try_acquire() else { return };
    let file = file.to_owned();
    let reference = reference.clone();
    tokio::spawn(async move {
        let _slot = slot;
        let start = Instant::now();
        let result = candidate(&program, &file, stream, duration).await;
        let pieria_ms = start.elapsed().as_millis() as u64;
        match result {
            Ok(other) => tracing::info!(
                pieria_ms,
                starts_match = same_times(&reference.starts, &other.starts),
                audio_match = same_times(&reference.audio_from, &other.audio_from),
                seek_match = reference.seek_past == other.seek_past,
                "Pieria keyframe comparison"
            ),
            Err(reason) => {
                tracing::info!(pieria_ms, ?reason, "Pieria index unavailable")
            }
        }
    });
}

// ffprobe prints seconds to six places. Never apply this tolerance to a remux timestamp.
fn same_times(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x == y || (x - y).abs() <= 0.000001)
}

async fn candidate(
    program: &Path,
    file: &Path,
    stream: i64,
    duration: f64,
) -> Result<Keyframes, Failure> {
    let mut command = Command::new(program);
    command.arg("keyframes-source").arg(stream.to_string());
    let bytes = source::run(command, file, KEYFRAME_PROBE_TIMEOUT, MAX_INDEX).await?;
    let list = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
    select(list, stream, duration)
}

/// Select the last keyframe on or before each target for the copy planner.
pub(super) fn select(list: KeyframeList, stream: i64, duration: f64) -> Result<Keyframes, Failure> {
    let frames = &list.keyframes;
    if list.schema != pieria_probe::SCHEMA
        || usize::try_from(stream).ok() != Some(list.stream)
        || !duration.is_finite()
        || duration <= 0.0
        || frames.is_empty()
        || frames.windows(2).any(|w| w[0].pts_ns >= w[1].pts_ns)
    {
        return Err(Failure::Invalid);
    }
    let origin = i128::from(list.start_ns.unwrap_or_default());
    let reorder = list.reorder_frames.unwrap_or_default();
    let held = match (reorder, list.frame_rate) {
        (0, _) => Some(0.0),
        (n, Some((num, den))) if num > 0 && den > 0 => Some(n as f64 * den as f64 / num as f64),
        _ => None,
    };
    let mut result = Keyframes {
        starts: vec![0.0],
        seek_past: if reorder > 0 { 0.130434 } else { 0.0 } + 0.0005,
        audio_from: vec![f64::NEG_INFINITY],
    };
    // Walk the sorted index once. A tiny or repeated interval belongs to its predecessor.
    let mut next = 0;
    for n in 0..segment_count(duration) {
        let target = origin + i128::from(n) * (SEGMENT_SECONDS * 1e9) as i128;
        while next < frames.len() && i128::from(frames[next].pts_ns) <= target {
            next += 1;
        }
        let previous = result.starts.last().copied().unwrap_or_default();
        if n as f64 * SEGMENT_SECONDS - previous > MAX_COPY_SEGMENT + SEGMENT_SECONDS {
            return Err(Failure::Unsupported);
        }
        if next == 0 {
            continue;
        }
        let frame = frames[next - 1];
        let at = (i128::from(frame.pts_ns) - origin) as f64 / 1e9;
        if at > 0.5 && at < duration && at > previous + 0.001 {
            if at - previous > MAX_COPY_SEGMENT {
                return Err(Failure::Unsupported);
            }
            let dts = match frame.dts_ns {
                Some(ns) => ns as f64 / 1e9,
                None => frame.pts_ns as f64 / 1e9 - held.ok_or(Failure::Unsupported)?,
            };
            result.starts.push(at);
            result.audio_from.push(dts);
        }
    }
    if duration - result.starts.last().copied().unwrap_or_default() > MAX_COPY_SEGMENT {
        return Err(Failure::Unsupported);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pieria_probe::Keyframe;

    fn index() -> KeyframeList {
        KeyframeList {
            schema: pieria_probe::SCHEMA,
            stream: 2,
            start_ns: Some(-1_000_000_000),
            reorder_frames: Some(2),
            frame_rate: Some((24, 1)),
            keyframes: [-1, 4, 9, 14]
                .into_iter()
                .map(|s| Keyframe {
                    pts_ns: s * 1_000_000_000,
                    dts_ns: None,
                })
                .collect(),
        }
    }
    #[test]
    fn signed_start_and_audio_decode_time() {
        let mut list = index();
        list.keyframes[2].dts_ns = Some(8_900_000_000);
        let found = select(list, 2, 18.1).unwrap();
        assert_eq!(found.starts, [0., 5., 10., 15.]);
        assert_eq!(
            found.audio_from,
            [f64::NEG_INFINITY, 4. - 2. / 24., 8.9, 14. - 2. / 24.]
        );
        assert_eq!(found.seek_past, 0.130434 + 0.0005);
    }
    #[test]
    fn incompatible_or_incomplete_indexes() {
        let mut list = index();
        assert_eq!(select(list.clone(), 0, 12.), Err(Failure::Invalid));
        assert_eq!(select(list.clone(), 2, 50.), Err(Failure::Unsupported));
        list.frame_rate = None;
        assert_eq!(select(list.clone(), 2, 12.), Err(Failure::Unsupported));
        list.keyframes.swap(1, 2);
        assert_eq!(select(list, 2, 12.), Err(Failure::Invalid));
    }
    #[test]
    fn skips_slivers_and_repeated_points() {
        let mut list = index();
        list.keyframes[1].pts_ns = -500_000_000;
        let found = select(list, 2, 18.).unwrap();
        assert_eq!(found.starts, [0., 10.]);
        assert!(same_times(&found.audio_from, &found.audio_from));
        assert!(!same_times(&found.starts, &[0., 10.001]));
    }
    #[tokio::test]
    async fn compares_real_b_frames() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("copy.mp4");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=160x90:rate=24:duration=19",
                    "-c:v",
                    "libx264",
                    "-g",
                    "120",
                    "-keyint_min",
                    "120",
                    "-sc_threshold",
                    "0",
                    "-bf",
                    "3"
                ])
                .arg(&file)
                .status()
                .await
                .unwrap()
                .success()
        );
        let reference = reference(Path::new("ffprobe"), &file, 0, 19.)
            .await
            .unwrap();
        // Run with the index for this fixed GOP even on a builder without a Pieria binary.
        let mut fixed = index();
        fixed.stream = 0;
        fixed.start_ns = Some(0);
        for frame in &mut fixed.keyframes {
            frame.pts_ns += 1_000_000_000;
            frame.dts_ns = Some(frame.pts_ns - 83_333_333);
        }
        let other = select(fixed, 0, 19.).unwrap();
        let missing = dir.path().join("absent");
        let fallback = native::preferred(&missing, Path::new("ffprobe"), &file, 0, 19.)
            .await
            .unwrap();
        assert_eq!(fallback, reference);
        if let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") {
            // A missing ffprobe makes a silent fallback fail the test.
            let native = native::preferred(Path::new(&program), &missing, &file, 0, 19.)
                .await
                .unwrap();
            assert_eq!(native, reference);
            let real = candidate(Path::new(&program), &file, 0, 19.).await.unwrap();
            assert!(same_times(&other.starts, &real.starts));
            assert!(same_times(&other.audio_from, &real.audio_from));
            assert_eq!(other.seek_past, real.seek_past);
        }
        assert_eq!(reference.starts, [0., 5., 10., 15.]);
        assert!(same_times(&reference.starts, &other.starts));
        assert!(same_times(&reference.audio_from, &other.audio_from));
        assert_eq!(reference.seek_past, other.seek_past);
    }
}
