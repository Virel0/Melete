//! Match the requested track against the open source before deciding whether
//! Pieria can carry it. Never change a lossless or filtered playback plan.
use crate::probe::{AudioStream, MediaInfo};
use crate::transcode::{AudioCodec, Plan};
use pieria_probe::{Codec, Details, Report};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Selection {
    Silent,
    Copy(i64),
    Stereo(i64),
}

fn stereo(track: &AudioStream) -> bool {
    track.codec == "truehd"
        && track.profile.is_none()
        && track.channels == Some(2)
        && track.channel_layout.as_deref() == Some("stereo")
        && matches!(track.bit_depth, Some(16 | 24))
}

/// Avoid opening a file for an audio conversion we cannot serve.
pub(crate) fn eligible(plan: &Plan, media: Option<&MediaInfo>) -> bool {
    let Some(index) = plan.audio else { return true };
    match plan.audio_codec {
        AudioCodec::Copy => true,
        AudioCodec::Aac if plan.channels == 2 && plan.audio_filter.is_none() => {
            // A native-only header repair has no ordinary conversion fallback.
            media.is_some_and(|m| {
                !m.video.iter().any(|v| v.parameter_sets_in_stream_only)
                    && m.audio.iter().any(|a| a.index == index && stereo(a))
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
                if stream.codec != Codec::TrueHd
                    || !matches!(&stream.details, Details::Audio(a)
                        if a.sample_rate == Some(48_000) && a.atmos == Some(false))
                {
                    return None;
                }
                Some(Self::Stereo(index))
            }
            _ => None,
        }
    }

    pub(super) fn argument(self) -> String {
        match self {
            Self::Silent => "none".to_owned(),
            Self::Copy(i) => i.to_string(),
            Self::Stereo(i) => format!("aac:{i}"),
        }
    }

    // Reject a stale or incompatible helper returning video alone. Check
    // each TS cut and the fMP4 initialization map before giving it to a player.
    pub(super) async fn verify(self, data: Vec<u8>) -> Option<Vec<u8>> {
        if !matches!(self, Self::Stereo(_)) {
            return Some(data);
        }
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
                    if a.sample_rate == Some(48_000) && a.channels == Some(2)))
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
    fn truehd_preview_needs_an_unambiguous_stereo_bed() {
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
        assert!(stereo(&track));
        assert_eq!(Selection::Stereo(track.index).argument(), "aac:3");
        assert_eq!(Selection::Copy(track.index).argument(), "3");
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert!(!stereo(&track));
        track.profile = None;
        track.channels = Some(6);
        assert!(!stereo(&track));
        track.channels = Some(2);
        track.channel_layout = None;
        assert!(!stereo(&track));
        track.channel_layout = Some("stereo".into());
        track.bit_depth = None;
        assert!(!stereo(&track));
        track.bit_depth = Some(16);
        track.codec = "dts".into();
        assert!(!stereo(&track));
    }

    #[tokio::test]
    async fn conversion_refuses_unidentified_audio_even_with_aligned_packets() {
        assert!(Selection::Stereo(1).verify(vec![0x47; 376]).await.is_none());
    }
}
