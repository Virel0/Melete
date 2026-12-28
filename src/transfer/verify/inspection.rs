//! Only let a native probe supply a positive, unambiguous runtime check.
//! The reference probe retains all decisions to hold or set aside a file.
use super::*;
use crate::probe::{self, MediaInfo, ProbeError};

pub(super) async fn inspect(
    ffprobe: &Path,
    check: &Check,
    video: &Video<'_>,
    count: usize,
) -> Result<MediaInfo, ProbeError> {
    #[cfg(feature = "pieria")]
    if let Some(expected) = &check.expected
        && (count == 1 || matches!(expected, Expected::Episodes { .. }))
    {
        let name = video.name;
        return probe::pieria::import_video(ffprobe, video.path, Path::new(name), |info| {
            // Explicit matching audio is enough. A sidecar, missing tag or
            // ambiguous language still needs the reference media probe.
            check.needs.as_ref().is_none_or(|needed| {
                super::super::needs::lacking(name, info, &[], needed).is_none()
            }) && info
                .duration_seconds
                .is_some_and(|seconds| clear_match(expected, name, count == 1, seconds))
        })
        .await;
    }
    #[cfg(not(feature = "pieria"))]
    let _ = (check, count);
    probe::probe(ffprobe, video.path).await
}

#[cfg(feature = "pieria")]
fn clear_match(expected: &Expected, name: &str, only: bool, duration: f64) -> bool {
    // Keep rounding at a decision boundary on the reference clock. Apply
    // the existing release and episode mapping rules, including absolute
    // numbering. An unknown episode or runtime is never a positive match.
    duration.is_finite()
        && duration > 0.0
        && [duration - 1.0, duration + 1.0]
            .into_iter()
            .all(|seconds| match expected {
                Expected::Movie {
                    seconds: film,
                    longer_cut,
                } => movie_fits(seconds, *film, *longer_cut),
                Expected::Episodes {
                    season,
                    runtimes,
                    release,
                    numbered,
                } => matches!(
                    episode_matches(name, seconds, only, *season, runtimes, release, numbered),
                    Ok(true)
                ),
            })
}

#[cfg(all(test, feature = "pieria"))]
mod tests {
    use super::*;

    fn film(seconds: f64) -> Expected {
        Expected::Movie {
            seconds,
            longer_cut: false,
        }
    }

    #[test]
    fn unknown_or_borderline_runtimes_need_the_reference() {
        let expected = film(6000.0);
        for duration in [5399.0, 5400.0, 5400.5, 7199.5, 7200.0, 7201.0] {
            assert!(!clear_match(&expected, "movie.mp4", true, duration));
        }
        assert!(clear_match(&expected, "movie.mp4", true, 6000.0));
        for duration in [0.0, f64::NAN, f64::INFINITY] {
            assert!(!clear_match(&film(30.), "movie.mp4", true, duration));
        }
        let season = Expected::Episodes {
            season: 1,
            runtimes: HashMap::from([(1, 1500.0), (2, 1400.0)]),
            release: Episodes::None,
            numbered: HashMap::new(),
        };
        let fits = |name, only, seconds| clear_match(&season, name, only, seconds);
        assert!(fits("Show.S01E01.mkv", false, 1500.0));
        assert!(fits("Show.S01E01E02.mkv", false, 2900.0));
        assert!(!fits("Show.S01E01.mkv", false, 1000.0));
        assert!(!fits("Show.S01E03.mkv", false, 1400.0));
        assert!(!fits("Show.mkv", true, 1500.0));
        assert!(!fits("Show.mkv", false, 1500.0));
    }

    #[tokio::test]
    #[ignore = "needs FFmpeg and MELETE_TEST_PIERIA"]
    async fn a_staged_import_uses_native_only_for_a_clear_match() {
        let cli = std::env::var_os("MELETE_TEST_PIERIA").expect("a Pieria helper");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".download.part");
        let made = tokio::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=64x48:r=24:d=2",
                "-c:v",
                "libx264",
                "-f",
                "mp4",
            ])
            .arg(&path)
            .status()
            .await
            .unwrap();
        assert!(made.success());
        let video = Video {
            name: "Film.MP4",
            path: &path,
        };
        let absent = Path::new("/nonexistent/ffprobe");
        let mut settings = Check {
            expected: Some(film(2.0)),
            needs: None,
            ffprobe: Some(absent.into()),
            measured: std::sync::Mutex::default(),
        };
        let reference = probe::probe(Path::new("ffprobe"), &path).await.unwrap();
        let checked = check(&settings, std::slice::from_ref(&video), &[]).await;
        let import = std::env::var_os("MELETE_PIERIA_IMPORT");
        if import.as_ref() == Some(&cli) && probe::pieria::comparison().is_none() {
            assert_eq!(checked, Ok(vec![]));
            assert_eq!(
                *settings.measured.lock().unwrap(),
                reference.duration_seconds
            );
        } else if import.is_none() || probe::pieria::comparison().is_some() {
            assert!(matches!(checked, Err(Stop::Retry(_))));
        }
        let fallback = |result| assert!(matches!(result, Err(ProbeError::Unavailable(_))));
        fallback(inspect(absent, &settings, &video, 2).await);
        settings.needs = crate::languages::Language::parse("en");
        assert!(settings.needs.is_some());
        fallback(inspect(absent, &settings, &video, 1).await);
        settings.needs = None;
        settings.expected = Some(film(7200.0));
        fallback(inspect(absent, &settings, &video, 1).await);
        settings.ffprobe = Some("ffprobe".into());
        assert!(matches!(
            check(&settings, &[video], &[]).await,
            Err(Stop::NotTheTitle(_))
        ));
    }

    #[tokio::test]
    #[ignore = "needs FFmpeg and MELETE_TEST_PIERIA"]
    async fn only_matching_tagged_audio_can_skip_a_language_check() {
        let cli = std::env::var_os("MELETE_TEST_PIERIA").expect("a Pieria helper");
        if std::env::var_os("MELETE_PIERIA_IMPORT") != Some(cli)
            || probe::pieria::comparison().is_some()
        {
            return;
        }
        for codec in ["libx264", "libx265"] {
            tagged_audio(codec).await;
        }
    }

    async fn tagged_audio(codec: &str) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".film.melete-part");
        let mut command = std::process::Command::new("ffmpeg");
        command.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=64x48:r=10:d=20",
            "-f",
            "lavfi",
            "-i",
            "sine=d=20:r=48000",
            "-metadata:s:a:0",
            "language=eng",
            "-c:v",
            codec,
        ]);
        if codec == "libx265" {
            command.args(["-x265-params", "pools=none:frame-threads=1:log-level=error"]);
        }
        let status = command
            .args(["-c:a", "aac", "-f", "mp4"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let video = Video {
            name: "movie.mp4",
            path: &path,
        };
        let mut settings = Check {
            expected: Some(film(20.)),
            needs: crate::languages::Language::parse("en"),
            measured: Default::default(),
            ffprobe: None,
        };
        let absent = dir.path().join("no-probe");
        let info = inspect(&absent, &settings, &video, 1).await.unwrap();
        assert_eq!(info.audio[0].language.as_deref(), Some("eng"));
        let reference = probe::probe(Path::new("ffprobe"), &path).await.unwrap();
        assert_eq!(info, reference);
        // A season pack needs both a known episode and a clear duration.
        settings.expected = Some(Expected::Episodes {
            season: 1,
            runtimes: HashMap::from([(1, 20.0), (2, 1500.0)]),
            release: Episodes::None,
            numbered: HashMap::new(),
        });
        for (name, expected) in [
            ("Show.S01E01.M4V", true),
            ("Show.S01E02.mp4", false),
            ("Show.S01E03.mp4", false),
            ("Show.S01E01.mkv", false),
        ] {
            let part = Video { name, path: &path };
            let result = inspect(&absent, &settings, &part, 2).await;
            if expected {
                assert_eq!(result.unwrap(), reference);
            } else {
                assert!(matches!(result, Err(ProbeError::Unavailable(_))));
            }
        }
        settings.expected = Some(film(20.));
        settings.needs = crate::languages::Language::parse("fr");
        assert!(matches!(
            inspect(&absent, &settings, &video, 1).await,
            Err(ProbeError::Unavailable(_))
        ));
    }
}
