//! Probe and extract the selected library track from one open file.
use super::*;

pub(crate) fn supported(program: &Path, track: &SubtitleStream) -> bool {
    program.is_absolute()
        && track.text
        && matches!(track.codec.as_str(), "subrip" | "webvtt" | "mov_text")
}

pub(crate) async fn extract(
    program: &Path,
    video: &Path,
    track: &SubtitleStream,
) -> Option<Vec<u8>> {
    if !supported(program, track) {
        return None;
    }
    let index = u32::try_from(track.index).ok()?;
    let work = async {
        let file = media_source::local(video).await.ok()?;
        let mut probe = Command::new(program);
        probe.arg("probe-source");
        let bytes = invoke(probe, file.as_ref(), MAX_REPORT).await.ok()?;
        let report = serde_json::from_slice(&bytes).ok()?;
        let probed = adapter::decode(&report).ok()?;
        if !probed.info.subtitles.contains(track) {
            return None;
        }

        let mut command = Command::new(program);
        command
            .arg("subtitles-source")
            .arg(index.to_string())
            .args(["--to", "webvtt"]);
        let vtt = invoke(command, file.as_ref(), MAX_REPORT).await.ok()?;
        valid(&vtt).then_some(vtt)
    };
    tokio::time::timeout(Duration::from_secs(5), work)
        .await
        .ok()?
}

fn valid(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    // Pieria writes cue timings directly after the header, without identifiers or settings.
    static TIME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:[0-9]{2,}:)?[0-5][0-9]:[0-5][0-9]\.[0-9]{3}$")
            .expect("valid WebVTT timestamp pattern")
    });
    let mut lines = text.lines();
    !text.contains('\0')
        && lines.next() == Some("WEBVTT")
        && lines.next() == Some("")
        && lines
            .next()
            .and_then(|line| line.split_once(" --> "))
            .is_some_and(|(from, to)| TIME.is_match(from) && TIME.is_match(to))
        && lines.next().is_some_and(|line| !line.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_a_header_and_a_cue_before_caching() {
        assert!(valid(b"WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHello\n"));
        for data in [
            &b"WEBVTT\n\n"[..],
            b"WEBVTT\n\n00:00.000 --> 00:01.000\n",
            b"WEBVTT\n\n00:00.000 --> 00:60.000\nHello",
            b"WEBVTT\n\nNOTE --> hello",
            b"WEBVTT\n\n00:00.000 --> 00:01.000\n\xFF",
            b"WEBVTT\n\n00:00.000 --> 00:01.000\n\0",
            b"SRT\n\n00:00.000 --> 00:01.000",
        ] {
            assert!(!valid(data));
        }
    }
}
