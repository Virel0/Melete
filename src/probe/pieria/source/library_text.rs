//! Probe and extract the selected library track from one open file.
use super::*;

/// Part of the cache key of what this trial writes. Raise it with a change to what comes out,
/// so tracks cached before are made again.
const TRIAL: u32 = 3;

/// The cache key of a track read by this trial, from its ordinary one.
pub(crate) fn key(ordinary: &str) -> String {
    ordinary.replacen("-s", &format!("-sp{TRIAL}."), 1)
}

/// The helper has to understand the movie's edits before we can accept MP4 text.
pub(crate) fn supported(program: &Path, track: &SubtitleStream) -> bool {
    program.is_absolute()
        && track.text
        && matches!(track.codec.as_str(), "subrip" | "webvtt" | "mov_text")
}

pub(crate) async fn extract(
    program: &Path,
    video: &Path,
    media: &MediaInfo,
    track: &SubtitleStream,
) -> Option<Vec<u8>> {
    if !supported(program, track) || !media.subtitles.contains(track) {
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
        if !same_tracks(media, &probed.info) {
            return None;
        }

        let mut command = Command::new(program);
        command
            .arg("subtitles-source")
            .arg(index.to_string())
            .args(["--to", "webvtt"]);
        if track.codec == "mov_text" {
            // Older helpers time MP4 text before edits. Make them decline the whole job.
            command.arg("--mp4-timeline");
        }
        let vtt = invoke(command, file.as_ref(), MAX_REPORT).await.ok()?;
        valid(&vtt).then_some(vtt)
    };
    tokio::time::timeout(Duration::from_secs(5), work)
        .await
        .ok()?
}

/// Whether both list the same tracks at the same places. One track matching isn't enough: cover
/// art counted at another place shifts the numbers, and two tracks can be tagged alike.
fn same_tracks(stored: &MediaInfo, found: &MediaInfo) -> bool {
    let places = |m: &MediaInfo| {
        let video = m.video.iter().map(|v| (v.index, v.codec.clone()));
        let audio = m.audio.iter().map(|a| (a.index, a.codec.clone()));
        video.chain(audio).collect::<Vec<_>>()
    };
    places(stored) == places(found)
        && stored.subtitles.len() == found.subtitles.len()
        && stored.subtitles.iter().zip(&found.subtitles).all(|(a, b)| {
            let tags = |s: &SubtitleStream| {
                (
                    s.index,
                    s.codec.clone(),
                    s.title.clone(),
                    s.default,
                    s.forced,
                )
            };
            tags(a) == tags(b) && same_language(a.language.as_deref(), b.language.as_deref())
        })
}

/// A Matroska track can carry its language twice, "eng" and the newer "en-US". ffprobe gives
/// the first and Pieria the second.
fn same_language(a: Option<&str>, b: Option<&str>) -> bool {
    let base = |code: Option<&str>| {
        let code = crate::languages::Language::parse(code?)?.code();
        Some(code.split('-').next().unwrap_or_default().to_owned())
    };
    a == b || (base(a).is_some() && base(a) == base(b))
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

    #[test]
    fn every_track_has_to_be_where_ffprobe_found_it() {
        let track = |index: i64, language: &str| {
            serde_json::json!({"index":index,"codec":"subrip","language":language,"title":null,
                "default":false,"forced":false,"text":true})
        };
        let media = |subtitles: Value| -> MediaInfo {
            serde_json::from_value(serde_json::json!({"container":null,"duration_seconds":null,
                "bit_rate":null,"video":[],"audio":[],"subtitles":subtitles}))
            .unwrap()
        };
        let stored = media(serde_json::json!([track(3, "eng"), track(4, "eng")]));
        assert!(same_tracks(
            &stored,
            &media(serde_json::json!([track(3, "en"), track(4, "en-US")]))
        ));
        for other in [
            serde_json::json!([track(2, "eng"), track(3, "eng"), track(4, "eng")]),
            serde_json::json!([track(3, "eng")]),
            serde_json::json!([track(3, "eng"), track(4, "fra")]),
        ] {
            assert!(!same_tracks(&stored, &media(other)));
        }
    }

    #[test]
    fn only_supported_text_enters_the_trial_with_its_own_cache_key() {
        let mut track = SubtitleStream {
            index: 2,
            codec: "subrip".into(),
            language: None,
            title: None,
            default: false,
            forced: false,
            text: true,
        };
        let program = Path::new("/usr/bin/pieria");
        assert!(supported(program, &track));
        track.codec = "mov_text".into();
        assert!(supported(program, &track));
        assert!(!supported(Path::new("pieria"), &track));
        track.text = false;
        assert!(!supported(program, &track));
        track.text = true;
        track.codec = "ass".into();
        assert!(!supported(program, &track));
        // Still a key of the file's version, for the cache's cleanup.
        let ordinary = crate::subtitles::embedded_key(7, 2, 100, 5);
        let trial = key(&ordinary);
        assert_ne!(trial, ordinary);
        assert!(trial.starts_with("7-s") && trial.ends_with("-100-5"));
    }
}
