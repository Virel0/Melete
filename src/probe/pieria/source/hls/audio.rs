//! Match the requested track against the open source before deciding whether
//! Pieria can carry it. Never change a lossless or filtered playback plan.
use crate::probe::{AudioStream, MediaInfo};
use crate::transcode::{AudioCodec, AudioMode, Plan, audio_filter};
use pieria_probe::{AudioProfile, Codec, Details, Report};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Selection {
    Silent,
    Copy(i64),
    Stereo(i64),
    Mix30(i64),
    MixQuad(i64),
    Mix51(i64),
    Mix71(i64),
    Surround51(i64),
    Surround71(i64),
}

fn preview(track: &AudioStream, channels: i64, fmp4: bool) -> Option<Selection> {
    // ADTS does not have enough bits for channel configuration 12.
    if (channels == 8 && !fmp4) || track.channels != Some(channels) {
        return None;
    }
    bed(track)
}

fn bed(track: &AudioStream) -> Option<Selection> {
    if !matches!(
        (track.codec.as_str(), track.profile.as_deref()),
        ("truehd", None) | ("dts", Some("DTS-HD MA"))
    ) || !matches!(track.bit_depth, Some(16 | 24))
    {
        return None;
    }
    match (track.channels?, track.channel_layout.as_deref()?) {
        (2, "stereo") => Some(Selection::Stereo(track.index)),
        (6, "5.1(side)") => Some(Selection::Surround51(track.index)),
        (8, "7.1") => Some(Selection::Surround71(track.index)),
        _ => None,
    }
}

// Only the normal stereo mix has an equivalent host request. Keep the
// source layout explicit even though either mix yields two channels in
// both containers. Never forward the filter text to the helper.
fn conversion(
    track: &AudioStream,
    channels: i64,
    fmp4: bool,
    filter: Option<&str>,
) -> Option<Selection> {
    let Some(filter) = filter else {
        return preview(track, channels, fmp4);
    };
    let source = track.channels?;
    if channels != 2 || audio_filter(AudioMode::Normal, source, channels).as_deref() != Some(filter)
    {
        return None;
    }
    // The three-front and side-quad beds have a stereo conversion only.
    // A channel count alone also fits 2.1 and four front/centre speakers.
    if track.codec == "dts"
        && track.profile.as_deref() == Some("DTS-HD MA")
        && matches!(track.bit_depth, Some(16 | 24))
    {
        match (source, track.channel_layout.as_deref()?) {
            (3, "3.0") => return Some(Selection::Mix30(track.index)),
            (4, "quad(side)") => return Some(Selection::MixQuad(track.index)),
            _ => {}
        }
    }
    match bed(track)? {
        Selection::Surround51(i) => Some(Selection::Mix51(i)),
        Selection::Surround71(i) => Some(Selection::Mix71(i)),
        _ => None,
    }
}

/// Avoid opening a file for an audio conversion we cannot serve.
pub(crate) fn eligible(plan: &Plan, media: Option<&MediaInfo>) -> bool {
    let Some(index) = plan.audio else {
        return plan.audio_filter.is_none();
    };
    match plan.audio_codec {
        AudioCodec::Copy => plan.audio_filter.is_none(),
        AudioCodec::Aac => {
            // A native-only header repair has no ordinary conversion fallback.
            media.is_some_and(|m| {
                !m.video.iter().any(|v| v.parameter_sets_in_stream_only)
                    && m.audio.iter().any(|a| {
                        a.index == index
                            && conversion(a, plan.channels, plan.fmp4, plan.audio_filter.as_deref())
                                .is_some()
                    })
            })
        }
        _ => false,
    }
}

// A high-rate source must match both the saved track and the fresh
// speaker mask. The helper still returns 48 kHz AAC for both containers.
fn input_rate(track: &AudioStream, audio: &pieria_probe::Audio) -> bool {
    match audio.sample_rate {
        Some(48_000) => true,
        Some(192_000) if track.codec != "truehd" => false,
        Some(96_000 | 192_000) => {
            let channels = match bed(track) {
                Some(Selection::Stereo(_)) => 2,
                Some(Selection::Surround51(_)) => 6,
                _ => return false,
            };
            audio.channels == Some(u32::from(channels))
                && audio.speakers == pieria_probe::speakers::from_aac(channels)
                && matches!(audio.bit_depth, Some(16 | 24))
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
                if !supported || !input_rate(track, a) {
                    return None;
                }
                conversion(
                    track,
                    plan.channels,
                    plan.fmp4,
                    plan.audio_filter.as_deref(),
                )
            }
            _ => None,
        }
    }

    pub(super) fn argument(self) -> String {
        match self {
            Self::Silent => "none".to_owned(),
            Self::Copy(i) => i.to_string(),
            Self::Stereo(i) => format!("aac:{i}"),
            Self::Mix30(i) => format!("aac-mix30:{i}"),
            Self::MixQuad(i) => format!("aac-mixquad:{i}"),
            Self::Mix51(i) => format!("aac-mix51:{i}"),
            Self::Mix71(i) => format!("aac-mix71:{i}"),
            Self::Surround51(i) => format!("aac51:{i}"),
            Self::Surround71(i) => format!("aac71:{i}"),
        }
    }

    /// Expected channel count for a converted soundtrack.
    pub(super) fn converted_channels(self) -> Option<u8> {
        match self {
            Self::Stereo(_)
            | Self::Mix30(_)
            | Self::MixQuad(_)
            | Self::Mix51(_)
            | Self::Mix71(_) => Some(2),
            Self::Surround51(_) => Some(6),
            Self::Surround71(_) => Some(8),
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
            let configuration = if channels == 8 {
                aac_map(&data, 8, 12)?;
                12
            } else {
                channels
            };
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
                        && a.speakers == pieria_probe::speakers::from_aac(configuration)))
            .then_some(data)
        })
        .await
        .ok()?
    }
}

// The map alone cannot establish whether a mono core will expand to
// stereo. The source probe checks the actual frames. Here require the
// exact fixed layout that Pieria must have copied into the map.
pub(super) fn transport_map(data: &[u8], channels: i64) -> Option<()> {
    let n = u8::try_from(channels)
        .ok()
        .filter(|n| (1..=6).contains(n))?;
    aac_map(data, n, n)
}

// Verify the exact shape of Pieria's second track, never marker bytes in
// media. For converted 7.1 only configuration 12 signals side and rear.
fn aac_map(mut data: &[u8], channels: u8, configuration: u8) -> Option<()> {
    use super::take_box;
    take_box(&mut data, b"ftyp")?;
    let mut movie = take_box(&mut data, b"moov")?;
    take_box(&mut movie, b"mvhd")?;
    take_box(&mut movie, b"trak")?;
    let mut audio = take_box(&mut movie, b"trak")?;
    for kind in [b"mdia", b"minf", b"stbl", b"stsd"] {
        loop {
            let current = audio.get(4..8)?.try_into().ok()?;
            let body = take_box(&mut audio, current)?;
            if current == kind {
                audio = body;
                break;
            }
        }
    }
    let mut entries = audio.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
    let entry = take_box(&mut entries, b"mp4a")?;
    if !entries.is_empty() || entry.get(16..18)? != [0, channels] {
        return None;
    }
    let mut extra = entry.get(28..)?;
    let desc = take_box(&mut extra, b"esds")?;
    (extra.is_empty() && fixed_config(desc, configuration)).then_some(())
}

// FullBox, ES and decoder descriptors, buffer and bit rates, then
// decoder-specific AAC LC at 48 kHz with the selected layout and SL config.
fn fixed_config(desc: &[u8], configuration: u8) -> bool {
    // Pieria uses four bytes for every descriptor length. Leave the
    // two-byte ES ID and the eleven bytes of buffer and rate data free.
    desc.len() == 43
        && desc.starts_with(&[0, 0, 0, 0, 3, 128, 128, 128, 34])
        && desc.get(11..19) == Some(&[0, 4, 128, 128, 128, 20, 0x40, 0x15][..])
        && desc.ends_with(&[
            5,
            128,
            128,
            128,
            2,
            0x11,
            0x80 | (configuration << 3),
            6,
            128,
            128,
            128,
            1,
            2,
        ])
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
        assert_eq!(preview(&track, 2, false), Some(Selection::Stereo(3)));
        assert_eq!(Selection::Stereo(track.index).argument(), "aac:3");
        assert_eq!(Selection::Copy(track.index).argument(), "3");
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(preview(&track, 2, false), None);
        track.profile = None;
        track.channels = Some(6);
        assert_eq!(preview(&track, 2, false), None);
        assert_eq!(preview(&track, 6, false), None);
        track.channel_layout = Some("5.1(side)".into());
        assert_eq!(preview(&track, 6, false), Some(Selection::Surround51(3)));
        assert_eq!(Selection::Surround51(3).argument(), "aac51:3");
        assert_eq!(preview(&track, 2, false), None);
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(preview(&track, 6, false), None);
        track.profile = None;
        track.channel_layout = Some("5.1".into());
        assert_eq!(preview(&track, 6, false), None);
        track.channels = Some(8);
        track.channel_layout = Some("7.1".into());
        assert_eq!(preview(&track, 6, false), None);
        track.channels = Some(2);
        track.channel_layout = None;
        assert_eq!(preview(&track, 2, false), None);
        track.channel_layout = Some("stereo".into());
        track.bit_depth = None;
        assert_eq!(preview(&track, 2, false), None);
        track.bit_depth = Some(16);
        track.codec = "dts".into();
        assert_eq!(preview(&track, 2, false), None);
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
        assert_eq!(preview(&track, 6, false), Some(Selection::Surround51(2)));
        assert_eq!(preview(&track, 2, false), None);
        for profile in [
            None,
            Some("DTS"),
            Some("DTS-HD HRA"),
            Some("DTS-HD MA + DTS:X"),
        ] {
            track.profile = profile.map(String::from);
            assert_eq!(preview(&track, 6, false), None);
        }
        track.profile = Some("DTS-HD MA".into());
        track.channels = Some(2);
        track.channel_layout = Some("stereo".into());
        assert_eq!(preview(&track, 2, false), Some(Selection::Stereo(2)));
        track.channels = Some(8);
        track.channel_layout = Some("7.1".into());
        assert_eq!(preview(&track, 8, false), None);
        assert_eq!(preview(&track, 8, true), Some(Selection::Surround71(2)));
        assert_eq!(Selection::Surround71(2).argument(), "aac71:2");
        track.profile = Some("DTS-HD MA + DTS:X".into());
        assert_eq!(preview(&track, 8, true), None);
        track.codec = "truehd".into();
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(preview(&track, 8, true), None);
        track.profile = None;
        assert_eq!(preview(&track, 8, true), Some(Selection::Surround71(2)));
        track.channel_layout = Some("7.1(wide)".into());
        assert_eq!(preview(&track, 8, true), None);
        assert_eq!(preview(&track, 6, false), None);
    }

    #[test]
    fn stereo_mix_requires_the_exact_filter_and_a_matching_plain_bed() {
        let mut track = AudioStream {
            index: 3,
            codec: "truehd".into(),
            profile: None,
            channels: Some(6),
            channel_layout: Some("5.1(side)".into()),
            bit_depth: Some(24),
            language: None,
            title: None,
            default: false,
        };
        // Keep this selector tied to the gains implemented by the helper.
        assert_eq!(
            (
                crate::transcode::CENTRE_LEVEL,
                crate::transcode::SURROUND_LEVEL,
                crate::transcode::LFE_LEVEL
            ),
            (1.0, 0.707, 0.316)
        );
        let normal = audio_filter(AudioMode::Normal, 6, 2);
        let check = |track: &AudioStream| conversion(track, 2, false, normal.as_deref());
        assert_eq!(check(&track).unwrap().argument(), "aac-mix51:3");
        assert_eq!(conversion(&track, 2, false, None), None);
        assert_eq!(conversion(&track, 6, true, normal.as_deref()), None);
        for mode in [AudioMode::Dialogue, AudioMode::Levelled] {
            assert_eq!(
                conversion(&track, 2, true, audio_filter(mode, 6, 2).as_deref()),
                None
            );
        }
        track.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        assert_eq!(check(&track), None);
        track.codec = "dts".into();
        track.profile = Some("DTS-HD MA".into());
        track.channels = Some(8);
        assert_eq!(check(&track), None);
        track.channel_layout = Some("7.1".into());
        let selected = check(&track).unwrap();
        assert_eq!(selected.argument(), "aac-mix71:3");
        assert_eq!(selected.converted_channels(), Some(2));
        track.profile = Some("DTS-HD MA + DTS:X".into());
        assert_eq!(check(&track), None);
    }

    #[test]
    fn smaller_beds_require_a_normal_stereo_mix_and_exact_positions() {
        for (count, layout, selector, wrong) in [
            (3, "3.0", "aac-mix30:4", "2.1"),
            (4, "quad(side)", "aac-mixquad:4", "quad"),
        ] {
            let mut track = AudioStream {
                index: 4,
                codec: "dts".into(),
                profile: Some("DTS-HD MA".into()),
                channels: Some(count),
                channel_layout: Some(layout.into()),
                bit_depth: Some(24),
                language: None,
                title: None,
                default: false,
            };
            let mix = audio_filter(AudioMode::Normal, count, 2);
            let select = |track: &AudioStream| conversion(track, 2, false, mix.as_deref());
            let selection = select(&track).unwrap();
            assert_eq!(selection.argument(), selector);
            assert_eq!(selection.converted_channels(), Some(2));
            assert_eq!(conversion(&track, count, true, None), None);
            assert_eq!(conversion(&track, 2, false, None), None);
            track.channel_layout = Some(wrong.into());
            assert_eq!(select(&track), None);
            track.channel_layout = Some(layout.into());
            track.bit_depth = None;
            assert_eq!(select(&track), None);
            track.bit_depth = Some(16);
            track.profile = Some("DTS-HD MA + DTS:X".into());
            assert_eq!(select(&track), None);
        }
    }

    #[test]
    fn aac_71_requires_an_explicit_side_and_rear_pair() {
        let mut desc = [
            0, 0, 0, 0, 3, 128, 128, 128, 34, 0, 2, 0, 4, 128, 128, 128, 20, 64, 21, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 5, 128, 128, 128, 2, 17, 224, 6, 128, 128, 128, 1, 2,
        ];
        assert!(fixed_config(&desc, 12));
        for n in 0..desc.len() {
            assert!(!fixed_config(&desc[..n], 12));
        }
        for id in 0..16 {
            desc[36] = 0x80 | (id << 3);
            assert_eq!(fixed_config(&desc, 12), id == 12);
            for layout in 1..=6 {
                assert_eq!(fixed_config(&desc, layout), id == layout);
            }
        }
    }

    #[tokio::test]
    async fn conversion_refuses_unidentified_audio_even_with_aligned_packets() {
        assert!(Selection::Stereo(1).verify(vec![0x47; 376]).await.is_none());
    }
}
