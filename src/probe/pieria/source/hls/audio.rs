//! Match the requested track against the open source before deciding whether
//! Pieria can carry it. Never change a lossless or filtered playback plan.
use crate::probe::{AudioStream, MediaInfo};
use crate::transcode::{AudioCodec, Plan};
use pieria_probe::{AudioProfile, Codec, Details, Report};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Selection {
    Silent,
    Copy(i64),
    Stereo(i64),
    Surround51(i64),
}

fn preview(track: &AudioStream, channels: i64) -> Option<Selection> {
    if !matches!(
        (track.codec.as_str(), track.profile.as_deref()),
        ("truehd", None) | ("dts", Some("DTS-HD MA"))
    ) || track.channels != Some(channels)
        || !matches!(track.bit_depth, Some(16 | 24))
    {
        return None;
    }
    match (channels, track.channel_layout.as_deref()?) {
        (2, "stereo") => Some(Selection::Stereo(track.index)),
        (6, "5.1(side)") => Some(Selection::Surround51(track.index)),
        _ => None,
    }
}

/// Avoid opening a file for an audio conversion we cannot serve.
pub(crate) fn eligible(plan: &Plan, media: Option<&MediaInfo>) -> bool {
    let Some(index) = plan.audio else { return true };
    match plan.audio_codec {
        AudioCodec::Copy => true,
        AudioCodec::Aac if plan.audio_filter.is_none() => {
            // A native-only header repair has no ordinary conversion fallback.
            media.is_some_and(|m| {
                !m.video.iter().any(|v| v.parameter_sets_in_stream_only)
                    && m.audio
                        .iter()
                        .any(|a| a.index == index && preview(a, plan.channels).is_some())
            })
        }
        _ => false,
    }
}

impl Selection {
    pub(super) fn select(plan: &Plan, media: &MediaInfo, report: &Report) -> Option<Self> {
        let Some(index) = plan.audio else {
            return media.audio.is_empty().then_some(Self::Silent);
        };
        let track = media.audio.iter().find(|a| a.index == index)?;
        match plan.audio_codec {
            AudioCodec::Copy
                if track.codec == "aac"
                    || (plan.fmp4 && matches!(track.codec.as_str(), "ac3" | "eac3")) =>
            {
                Some(Self::Copy(index))
            }
            AudioCodec::Aac if eligible(plan, Some(media)) => {
                // The library record doesn't store the sample rate. Check it
                // on this exact stream in the freshly opened source.
                let stream = report.streams.get(usize::try_from(index).ok()?)?;
                let Details::Audio(a) = &stream.details else {
                    return None;
                };
                let supported = match (track.codec.as_str(), &stream.codec) {
                    ("truehd", Codec::TrueHd) => a.atmos == Some(false),
                    ("dts", Codec::Dts) => {
                        a.profile == Some(AudioProfile::DtsHdMa) && a.dts_x == Some(false)
                    }
                    _ => false,
                };
                if a.sample_rate != Some(48_000) || !supported {
                    return None;
                }
                preview(track, plan.channels)
            }
            _ => None,
        }
    }

    pub(super) fn argument(self) -> String {
        match self {
            Self::Silent => "none".to_owned(),
            Self::Copy(i) => i.to_string(),
            Self::Stereo(i) => format!("aac:{i}"),
            Self::Surround51(i) => format!("aac51:{i}"),
        }
    }

    /// Expected AAC configuration and channel count for a converted soundtrack.
    pub(super) fn converted_channels(self) -> Option<u8> {
        match self {
            Self::Stereo(_) => Some(2),
            Self::Surround51(_) => Some(6),
            _ => None,
        }
    }

    // Reject a stale or incompatible helper returning video alone. Check
    // each TS cut and the fMP4 initialization map before giving it to a player.
    pub(super) async fn verify(self, data: Vec<u8>) -> Option<Vec<u8>> {
        let Some(channels) = self.converted_channels() else {
            return Some(data);
        };
        tokio::task::spawn_blocking(move || {
            let report = pieria_probe::probe(data.as_slice(), &Default::default()).ok()?;
            let mut audio = report
                .streams
                .iter()
                .filter(|s| matches!(s.details, Details::Audio(_)));
            let track = audio.next()?;
            (audio.next().is_none()
                && track.codec == Codec::Aac
                && matches!(&track.details, Details::Audio(a)
                    if a.sample_rate == Some(48_000) && a.channels == Some(channels.into())
                        && a.speakers == pieria_probe::speakers::from_aac(channels)))
            .then_some(data)
        })
        .await
        .ok()?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truehd_preview_needs_the_exact_requested_bed() {
        let mut track = AudioStream {
            index: 3,
            codec: "truehd".into(),
            profile: None,
            channels: Some(2),
            channel_layout: Some("stereo".into()),
            bit_depth: Some(24),
            language: None,
            title: None,
            default: false,
        };
        assert_eq!(preview(&track, 2), Some(Selection::Stereo(3)));
        assert_eq!(Selection::Stereo(track.index).argument(), "aac:3");
        assert_eq!(Selection::Copy(track.index).argument(), "3");
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(preview(&track, 2), None);
        track.profile = None;
        track.channels = Some(6);
        assert_eq!(preview(&track, 2), None);
        assert_eq!(preview(&track, 6), None);
        track.channel_layout = Some("5.1(side)".into());
        assert_eq!(preview(&track, 6), Some(Selection::Surround51(3)));
        assert_eq!(Selection::Surround51(3).argument(), "aac51:3");
        assert_eq!(preview(&track, 2), None);
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(preview(&track, 6), None);
        track.profile = None;
        track.channel_layout = Some("5.1".into());
        assert_eq!(preview(&track, 6), None);
        track.channels = Some(8);
        track.channel_layout = Some("7.1".into());
        assert_eq!(preview(&track, 6), None);
        track.channels = Some(2);
        track.channel_layout = None;
        assert_eq!(preview(&track, 2), None);
        track.channel_layout = Some("stereo".into());
        track.bit_depth = None;
        assert_eq!(preview(&track, 2), None);
        track.bit_depth = Some(16);
        track.codec = "dts".into();
        assert_eq!(preview(&track, 2), None);
    }

    #[test]
    fn master_audio_preserves_an_exact_unfiltered_bed_only() {
        let mut track = AudioStream {
            index: 2,
            codec: "dts".into(),
            profile: Some("DTS-HD MA".into()),
            channels: Some(6),
            channel_layout: Some("5.1(side)".into()),
            bit_depth: Some(24),
            language: None,
            title: None,
            default: true,
        };
        assert_eq!(preview(&track, 6), Some(Selection::Surround51(2)));
        assert_eq!(preview(&track, 2), None);
        for profile in [
            None,
            Some("DTS"),
            Some("DTS-HD HRA"),
            Some("DTS-HD MA + DTS:X"),
        ] {
            track.profile = profile.map(String::from);
            assert_eq!(preview(&track, 6), None);
        }
        track.profile = Some("DTS-HD MA".into());
        track.channels = Some(2);
        track.channel_layout = Some("stereo".into());
        assert_eq!(preview(&track, 2), Some(Selection::Stereo(2)));
        track.channels = Some(8);
        track.channel_layout = Some("7.1".into());
        assert_eq!(preview(&track, 8), None);
        assert_eq!(preview(&track, 6), None);
    }

    #[tokio::test]
    async fn conversion_refuses_unidentified_audio_even_with_aligned_packets() {
        assert!(Selection::Stereo(1).verify(vec![0x47; 376]).await.is_none());
    }
}
