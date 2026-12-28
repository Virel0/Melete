//! Converting video on an Intel or AMD graphics chip, through VA-API: which device it is, what
//! it can encode, and its ffmpeg arguments.
//!
//! One command line suits every chip: frames the chip can't decode are decoded on the processor
//! and handed to it. HDR's colours are fixed on the processor, on the smaller picture the chip
//! already made: chips differ in whether they can, and handing frames to Vulkan for it came out
//! blank on a tested one, with ffmpeg reporting success. So the check looks at the picture too.

use super::tonemap::quick_tonemap;
use super::*;

/// Where the graphics devices are, and what the system says about each.
const DEVICES: (&str, &str) = ("/dev/dri", "/sys/class/drm");
/// Intel's and AMD's PCI vendor ids.
const VENDORS: [&str; 2] = ["0x8086", "0x1002"];
/// Frames between keyframes at most: more than a segment's, whose own are forced.
const KEYFRAMES_APART: &str = "600";
/// The checked picture's size, and how far apart its darkest and lightest points are at least.
const LOOKED_AT: (usize, usize) = (32, 18);
const CONTRAST: u8 = 60;

/// An Intel or AMD graphics chip, and what it encodes beside H.264.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Chip {
    /// Its device's number, N in `/dev/dri/renderDN`; None to look for it.
    pub node: Option<u16>,
    pub hevc: bool,
    /// HEVC in 10 bits, as HDR is.
    pub hevc_ten_bit: bool,
    pub av1: bool,
}

impl Chip {
    /// Whether it encodes what a plan makes.
    pub(super) fn encodes(self, plan: &Plan) -> bool {
        match plan.codec {
            VideoCodec::Hevc if plan.ten_bit => self.hevc_ten_bit,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::Av1 => self.av1,
            VideoCodec::H264 | VideoCodec::Copy => true,
        }
    }

    /// What it encodes, in words.
    fn words(self) -> String {
        let also = [
            (self.hevc, "HEVC"),
            (self.hevc_ten_bit, "HEVC in 10 bits"),
            (self.av1, "AV1"),
        ];
        let mut words = vec!["H.264"];
        words.extend(also.iter().filter(|(can, _)| *can).map(|(_, name)| *name));
        words.join(", ")
    }
}

/// The number of the first Intel or AMD device among `devices`, going by its vendor in `about`.
fn find_node(devices: &Path, about: &Path) -> Option<u16> {
    let mut nodes: Vec<u16> = std::fs::read_dir(devices)
        .ok()?
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_prefix("renderD")?
                .parse()
                .ok()
        })
        .collect();
    nodes.sort_unstable();
    nodes.into_iter().find(|node| {
        std::fs::read_to_string(about.join(format!("renderD{node}/device/vendor")))
            .is_ok_and(|vendor| VENDORS.contains(&vendor.trim()))
    })
}

/// ffmpeg's options before the input: the chip, and decoding on it.
pub(super) fn vaapi_input_args(chip: Chip, decode: bool) -> Vec<String> {
    let node = chip.node.unwrap_or(128);
    let device = format!("vaapi=va:/dev/dri/renderD{node}");
    let mut args = vec!["-init_hw_device", &device, "-filter_hw_device", "va"];
    if decode {
        args.extend(["-hwaccel", "vaapi", "-hwaccel_device", "va"]);
        args.extend(["-hwaccel_output_format", "vaapi"]);
    }
    args.into_iter().map(str::to_owned).collect()
}

/// Scaling and tone mapping, and whether the frames end on the chip rather than in memory.
fn vaapi_scale_and_tonemap(plan: &Plan, abilities: Abilities) -> (Vec<String>, bool) {
    // Its metadata has to reach the tone mapper with the picture it was made for.
    if plan.dolby_vision_only && plan.tonemap {
        return (software_scale_and_tonemap(plan, abilities), false);
    }
    let format = if plan.ten_bit || plan.tonemap {
        "p010"
    } else {
        "nv12"
    };
    let in_memory = if format == "p010" { "p010le" } else { "nv12" };
    let size = plan
        .height
        .map_or_else(String::new, |h| format!("w=-2:h={h}:"));
    let mut steps = vec![
        // Frames already on the chip pass both untouched.
        format!("format={in_memory}|vaapi"),
        "hwupload".to_owned(),
        format!("scale_vaapi={size}format={format}"),
    ];
    if plan.tonemap {
        steps.extend(["hwdownload".into(), "format=p010le".into()]);
        let tonemap = quick_tonemap(abilities);
        // Straight to the chip's format: a tenth quicker than converting to it afterwards.
        steps.push(match abilities.tonemapx {
            true => format!("{tonemap}:format=nv12"),
            false => tonemap.into(),
        });
    }
    (steps, !plan.tonemap)
}

/// The filters of a plan without burned-in subtitles.
pub(super) fn vaapi_filters(plan: &Plan, abilities: Abilities) -> Vec<String> {
    let (mut steps, on_chip) = vaapi_scale_and_tonemap(plan, abilities);
    if !on_chip {
        steps.extend(["format=nv12".into(), "hwupload".into()]);
    }
    steps
}

/// The filters before subtitles are drawn, which happens in memory.
pub(super) fn vaapi_before_drawing(plan: &Plan, abilities: Abilities) -> Vec<String> {
    let (mut steps, on_chip) = vaapi_scale_and_tonemap(plan, abilities);
    if on_chip {
        steps.extend(["hwdownload".into(), "format=nv12".into()]);
    }
    steps
}

/// The encoder. Its bit rate varies: a constant one fills still pictures with padding.
pub(super) fn vaapi_encoder(codec: VideoCodec) -> [&'static str; 6] {
    let encoder = match codec {
        VideoCodec::Hevc => "hevc_vaapi",
        VideoCodec::Av1 => "av1_vaapi",
        VideoCodec::H264 | VideoCodec::Copy => "h264_vaapi",
    };
    ["-c:v", encoder, "-rc_mode", "VBR", "-g", KEYFRAMES_APART]
}

/// A second of a generated picture through the chip as a conversion goes, to standard output.
fn chip_check_args(chip: Chip, codec: VideoCodec, ten_bit: bool) -> Vec<OsString> {
    let plan = Plan {
        codec,
        ten_bit,
        height: Some(360),
        ..check_plan()
    };
    let hw = Hardware::Vaapi(chip);
    let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(OsString::from)
        .into();
    args.extend(
        vaapi_input_args(chip, false)
            .into_iter()
            .map(OsString::from),
    );
    let filters = vaapi_filters(&plan, Abilities::default()).join(",");
    let picture = "testsrc2=duration=1:size=1280x720:rate=24";
    args.extend(["-f", "lavfi", "-i", picture, "-vf", &filters].map(OsString::from));
    video_encoder_args(&plan, hw, &mut args);
    // The file a player gets HEVC and AV1 in, and one that takes their labels.
    let whole = "frag_keyframe+empty_moov";
    args.extend(["-movflags", whole, "-f", "mp4", "pipe:1"].map(OsString::from));
    args
}

/// Whether the chip encodes `codec`, and a picture comes out; why not, when it doesn't.
async fn chip_encodes(
    ffmpeg: &Path,
    chip: Chip,
    codec: VideoCodec,
    ten_bit: bool,
) -> Result<(), String> {
    let made = check_run(ffmpeg, chip_check_args(chip, codec, ten_bit), Vec::new()).await?;
    let (width, height) = LOOKED_AT;
    let filters = format!("scale={width}:{height},format=gray");
    let look = [
        "-hide_banner",
        "-v",
        "error",
        "-i",
        "pipe:0",
        "-vf",
        &filters,
    ];
    let mut look: Vec<OsString> = look.map(OsString::from).into();
    look.extend(["-frames:v", "1", "-f", "rawvideo", "pipe:1"].map(OsString::from));
    let picture = check_run(ffmpeg, look, made).await?;
    let (dark, light) = (picture.iter().min(), picture.iter().max());
    match (dark, light) {
        (Some(dark), Some(light)) if light - dark >= CONTRAST => Ok(()),
        _ => Err("the test encode came out blank".into()),
    }
}

/// The chip and what it encodes, or why it can't be used.
pub(super) async fn check_chip(ffmpeg: &Path, chip: Chip) -> Result<Chip, String> {
    let node = chip
        .node
        .or_else(|| find_node(Path::new(DEVICES.0), Path::new(DEVICES.1)))
        .ok_or("no Intel or AMD graphics chip in /dev/dri")?;
    let mut found = Chip {
        node: Some(node),
        ..Chip::default()
    };
    chip_encodes(ffmpeg, found, VideoCodec::H264, false).await?;
    let can = async |codec, ten_bit| {
        let tried = chip_encodes(ffmpeg, found, codec, ten_bit).await;
        if let Err(why) = &tried {
            tracing::debug!(
                ?codec,
                ten_bit,
                why,
                "the graphics chip doesn't encode this"
            );
        }
        tried.is_ok()
    };
    let hevc = can(VideoCodec::Hevc, false).await;
    let hevc_ten_bit = hevc && can(VideoCodec::Hevc, true).await;
    let av1 = can(VideoCodec::Av1, false).await && can(VideoCodec::Av1, true).await;
    (found.hevc, found.hevc_ten_bit, found.av1) = (hevc, hevc_ten_bit, av1);
    tracing::info!(
        node,
        encodes = found.words(),
        "the graphics chip was checked"
    );
    Ok(found)
}

#[cfg(test)]
mod tests;
