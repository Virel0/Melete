//! Map the versioned report into library fields. No database, process or server access.
use super::*;
use pieria_probe::{
    Audio, AudioProfile, Chroma, Codec, Container, Details, Hdr, Report, Stream, Video, speakers,
};

/// The format name stored in the library.
pub(super) fn container_name(c: Container) -> &'static str {
    match c {
        Container::Matroska | Container::WebM => "matroska,webm",
        Container::QuickTime | Container::Mp4 => "mov,mp4,m4a,3gp,3g2,mj2",
        Container::MpegTs => "mpegts",
        Container::MpegPs => "mpeg",
        Container::Ogg => "ogg",
        Container::Avi => "avi",
        Container::Asf => "asf",
        Container::Flac => "flac",
        Container::Wave => "wav",
        Container::Aiff => "aiff",
        Container::WavPack => "wv",
        Container::Ape => "ape",
        Container::Musepack => "mpc",
        Container::Mp3 => "mp3",
        Container::Adts => "aac",
        Container::Ac3 => "ac3",
        Container::Eac3 => "eac3",
        Container::Dts => "dts",
        Container::TrueHd => "truehd",
    }
}

/// The report is sound, but names a codec Melete's fields have no name for.
#[derive(Debug)]
pub(super) struct Unmapped;

impl std::fmt::Display for Unmapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("codec needs a fallback")
    }
}

impl std::error::Error for Unmapped {}

fn codec_name(codec: &Codec) -> anyhow::Result<String> {
    let name = match codec {
        Codec::Mpeg4Part2 => "mpeg4",
        Codec::MovText => "mov_text",
        Codec::Pgs => "hdmv_pgs_subtitle",
        Codec::VobSub => "dvd_subtitle",
        Codec::DvbSub => "dvb_subtitle",
        // ffprobe names both of SubStation Alpha's versions so.
        Codec::Ssa => "ass",
        // Musepack's two versions are one here and two to ffprobe.
        Codec::Other(_) | Codec::Pcm | Codec::DtsUhd | Codec::Musepack => {
            return Err(Unmapped.into());
        }
        _ => {
            return Ok(serde_json::to_value(codec)?
                .as_str()
                .context("codec")?
                .to_owned());
        }
    };
    Ok(name.into())
}

fn label(value: &Option<String>) -> Option<String> {
    value.clone().filter(|v| !v.is_empty() && v != "und")
}

fn profile(a: &Audio, codec: &str) -> Option<String> {
    if a.atmos == Some(true) {
        return match codec {
            "eac3" => Some("Dolby Digital Plus + Dolby Atmos".into()),
            "truehd" => Some("Dolby TrueHD + Dolby Atmos".into()),
            _ => None,
        };
    }
    use AudioProfile::*;
    Some(
        match a.profile? {
            AacLc => "LC",
            HeAac => "HE-AAC",
            HeAacV2 => "HE-AACv2",
            AacLd => "LD",
            AacEld => "ELD",
            Dts => "DTS",
            DtsEs => "DTS-ES",
            Dts96 => "DTS 96/24",
            DtsHdHra => "DTS-HD HRA",
            DtsHdMa if a.dts_x == Some(true) => "DTS-HD MA + DTS:X",
            DtsHdMa => "DTS-HD MA",
            DtsExpress => "DTS Express",
        }
        .into(),
    )
}

fn layout(a: &Audio, codec: &str) -> Option<String> {
    use speakers::{
        C, CH, CS, L, LFE1, LH, LHS, LS, LSR, LSS, LW, OH, R, RH, RHS, RS, RSR, RSS, RW,
    };
    // Vorbis has one order of speakers for each number of channels, so a report may leave it out.
    let mask = a.speakers.or_else(|| match codec {
        "vorbis" => speakers::from_xiph(a.channels?),
        _ => None,
    })?;
    if mask.count_ones() != a.channels? {
        return None;
    }
    let front = L | R;
    let surround = front | C | LS | RS | LFE1;
    // Pieria uses the same surround pair for these codecs' back channels and for the others'
    // side channels, when no other pair is present.
    let back = matches!(codec, "aac" | "opus" | "vorbis");
    let name = match mask {
        C => "mono",
        x if x == front => "stereo",
        x if x == front | LFE1 => "2.1",
        x if x == front | C => "3.0",
        x if x == front | CS => "3.0(back)",
        x if x == front | C | LFE1 => "3.1",
        x if x == front | C | CS => "4.0",
        x if x == front | C | CS | LFE1 => "4.1",
        x if x == front | LSR | RSR => "quad",
        x if x == front | LS | RS && (back || codec == "flac") => "quad",
        x if x == front | LS | RS => "quad(side)",
        x if x == front | C | LS | RS && back => "5.0",
        x if x == front | C | LS | RS => "5.0(side)",
        x if x == surround && back => "5.1",
        x if x == surround => "5.1(side)",
        x if x == front | C | CS | LFE1 | LSS | RSS => "6.1",
        x if x == front | C | LFE1 | LSR | RSR | LSS | RSS => "7.1",
        x if x == front | C | LSR | RSR | LFE1 => "5.1",
        x if x == surround | LSR | RSR => "7.1",
        x if x == surround | CS && codec == "aac" => "6.1(back)",
        x if x == surround | CS => "6.1",
        x if x == surround | LH | RH || x == surround | LHS | RHS => "5.1.2",
        x if x == surround | LW | RW => "7.1(wide)",
        x if x == surround | CS | OH => "8 channels (FL+FR+FC+LFE+BC+SL+SR+TC)",
        x if x == surround | CS | CH => "8 channels (FL+FR+FC+LFE+BC+SL+SR+TFC)",
        _ => return None,
    };
    Some(name.into())
}

fn pixels(v: &Video, codec: &str) -> Option<String> {
    // MPEG-2 has no other depth, so the report leaves it out.
    let depth = v
        .bit_depth
        .or_else(|| (codec == "mpeg2video").then_some(8))?;
    let avc_or_hevc = matches!(codec, "h264" | "hevc");
    let matrix = v.colour.map(|c| c.matrix);
    let full = v.colour.and_then(|c| c.full_range) == Some(true);
    let prefix = match v.chroma? {
        // Matrix 0 means the samples are green, blue and red.
        Chroma::Yuv444 if avc_or_hevc && matrix == Some(0) => "gbrp",
        Chroma::Yuv420 if avc_or_hevc && full && depth == 8 => "yuvj420p",
        Chroma::Yuv422 if avc_or_hevc && full && depth == 8 => "yuvj422p",
        Chroma::Yuv444 if avc_or_hevc && full && depth == 8 => "yuvj444p",
        Chroma::Yuv420 => "yuv420p",
        Chroma::Yuv422 => "yuv422p",
        Chroma::Yuv444 => "yuv444p",
        Chroma::Monochrome => "gray",
    };
    match depth {
        8 => Some(prefix.into()),
        bits @ (9 | 10 | 12 | 14 | 16) => Some(format!("{prefix}{bits}le")),
        _ => None,
    }
}

fn video(v: &Video, index: i64, codec: String, mp4: bool) -> VideoStream {
    let dolby_vision = v.dolby_vision.map(|d| DolbyVision {
        profile: Some(d.profile.into()),
        fallback: match d.compatibility {
            1 | 6 => Some("hdr10"),
            2 => Some("sdr"),
            4 => Some("hlg"),
            _ => None,
        }
        .map(Into::into),
    });
    let hdr = if dolby_vision.is_some() {
        Some("Dolby Vision")
    } else {
        v.hdr.map(|h| match h {
            Hdr::Pq => "HDR10",
            Hdr::Hlg => "HLG",
        })
    }
    .map(Into::into);
    VideoStream {
        index,
        interlaced: v.interlaced == Some(true),
        parameter_sets_in_stream_only: mp4 && codec == "hevc" && v.parameter_sets_in_stream_only,
        pixel_format: pixels(v, &codec),
        codec,
        profile: v.profile_name.map(Into::into),
        width: Some(v.width.into()),
        height: Some(v.height.into()),
        frame_rate: v
            .average_frame_rate
            .or(v.frame_rate)
            .and_then(|(n, d)| frame_rate(Some(&format!("{n}/{d}")))),
        hdr,
        dolby_vision,
    }
}

fn audio(s: &Stream, a: &Audio, index: i64, codec: String) -> AudioStream {
    let mut mapped = AudioStream {
        index,
        profile: profile(a, &codec),
        channel_layout: layout(a, &codec),
        codec,
        channels: a.channels.map(Into::into),
        language: label(&s.language),
        title: label(&s.title),
        default: s.default,
        bit_depth: a.bit_depth.filter(|&d| d > 0).map(Into::into),
    };
    // A lossy DTS stream's source precision is not a lossless sample size.
    if s.codec == Codec::Dts && a.profile != Some(AudioProfile::DtsHdMa) {
        mapped.bit_depth = None;
    }
    // DTS Express exposes the embedded stereo downmix to both decoders.
    // The extension header describes the full encoded presentation.
    if s.codec == Codec::Dts
        && a.profile == Some(AudioProfile::DtsExpress)
        && a.channels.is_some_and(|n| n > 2)
    {
        mapped.channels = Some(2);
        mapped.channel_layout = Some("stereo".into());
    }
    mapped
}

fn seconds(ns: u64) -> f64 {
    ns.saturating_add(500).div_euclid(1000) as f64 / 1e6
}

fn chapters(r: &Report) -> Vec<Chapter> {
    let mut result = Vec::new();
    let mut last = 0;
    for (i, c) in r.chapters.iter().enumerate() {
        // Without an end of its own, a chapter lasts until the next one or the file's end,
        // as ffprobe has it.
        let next = r.chapters.get(i + 1).map(|n| n.start_ns);
        let Some(end) = c.end_ns.or(next).or(r.duration_ns) else {
            continue;
        };
        if c.start_ns < last || end <= c.start_ns {
            continue;
        }
        last = c.start_ns;
        let title = c
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        result.push(Chapter {
            start: seconds(c.start_ns),
            end: seconds(end),
            title,
        });
    }
    result
}

/// A probe that cannot identify a stream unambiguously is unusable.
pub(super) fn decode(r: &Report) -> anyhow::Result<Probed> {
    anyhow::ensure!(
        r.schema == pieria_probe::SCHEMA,
        "unexpected report version"
    );
    let mut info = MediaInfo {
        container: Some(container_name(r.container).to_owned()),
        duration_seconds: r.duration_ns.map(seconds),
        bit_rate: r.bit_rate.map(i64::try_from).transpose()?,
        video: vec![],
        audio: vec![],
        subtitles: vec![],
    };
    let mp4 = matches!(r.container, Container::Mp4 | Container::QuickTime);
    let mut longest = None;
    for (pos, s) in r.streams.iter().enumerate() {
        anyhow::ensure!(pos == s.index, "ambiguous stream order");
        if matches!(s.details, Details::Other) {
            continue;
        }
        let index = i64::try_from(pos)?;
        let codec = codec_name(&s.codec)?;
        match &s.details {
            Details::Video(v) => {
                longest = longest.max(s.duration_ns.filter(|&t| t > 0));
                info.video.push(video(v, index, codec, mp4));
            }
            Details::Audio(a) => info.audio.push(audio(s, a, index, codec)),
            Details::Subtitle(_) => info.subtitles.push(SubtitleStream {
                index,
                text: TEXT_SUBTITLES.contains(&codec.as_str()),
                codec,
                language: label(&s.language),
                title: label(&s.title),
                default: s.default,
                forced: s.forced,
            }),
            Details::Other => {}
        }
    }
    if let Some(d) = longest.map(seconds) {
        info.duration_seconds = Some(info.duration_seconds.map_or(d, |f| d.min(f)));
    }
    Ok(Probed {
        info,
        chapters: Some(chapters(r)),
    })
}
