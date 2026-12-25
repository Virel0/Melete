//! Plans for copies only the Pieria helper can make, never sent to the ordinary muxer.

use super::*;

/// Explicit single-layer output must never reach an ordinary muxer.
pub(crate) fn vision_copy(
    input: PathBuf,
    info: &MediaInfo,
    settings: &Settings,
    hw: Hardware,
    mode: VisionFallback,
) -> Result<Plan, &'static str> {
    let [video] = info.video.as_slice() else {
        return Err("Dolby Vision requires a single video track");
    };
    let source = video
        .dolby_vision
        .as_ref()
        .and_then(|v| Some((v.profile?, v.fallback.as_deref()?)));
    let compatible = match mode {
        VisionFallback::Profile81 => {
            settings.dolby_vision == Some(true) && source == Some((7, "hdr10"))
        }
        VisionFallback::Base => matches!(source, Some((7 | 8, "hdr10") | (8, "hlg"))),
    };
    if !compatible
        || settings.video_codec != Some(VideoCodec::Copy)
        || settings.dolby_vision_profile_7 == Some(true)
        || settings.burn_subtitle.is_some()
        || video.codec != "hevc"
        || video.hdr.as_deref() != Some("Dolby Vision")
    {
        return Err("requested Dolby Vision fallback unavailable");
    }
    let mut plan = make_plan(input, info, settings, hw, CopyInput::Rebuild)?;
    plan.dolby_vision = mode == VisionFallback::Profile81;
    plan.vision_fallback = Some(mode);
    Ok(plan)
}

/// Only delivery's native-only branch can request a two-layer copy.
/// An ordinary plan must always keep Profile 7 on its HDR10 path.
pub(crate) fn dual_layer_copy(
    input: PathBuf,
    info: &MediaInfo,
    settings: &Settings,
    hw: Hardware,
) -> Result<Plan, &'static str> {
    let [video] = info.video.as_slice() else {
        return Err("dual-layer copy requires a single video track");
    };
    if settings.video_codec != Some(VideoCodec::Copy)
        || settings.dolby_vision_profile_7 != Some(true)
        || settings.burn_subtitle.is_some()
        || video.codec != "hevc"
        || video.hdr.as_deref() != Some("Dolby Vision")
        || !video
            .dolby_vision
            .as_ref()
            .is_some_and(|v| v.profile == Some(7) && v.fallback.as_deref() == Some("hdr10"))
    {
        return Err("dual-layer Dolby Vision copy unavailable");
    }
    let mut plan = make_plan(input, info, settings, hw, CopyInput::Rebuild)?;
    plan.dolby_vision = true;
    plan.dual_layer = true;
    Ok(plan)
}

/// Only a native Dolby Vision copy may rebuild an empty hvcC. Never
/// submit this plan to the ordinary muxer, even if preflight fails.
pub(crate) fn rebuilding_headers(
    input: PathBuf,
    info: &MediaInfo,
    settings: &Settings,
    hw: Hardware,
) -> Result<Plan, &'static str> {
    let plan = make_plan(input, info, settings, hw, CopyInput::Rebuild)?;
    if plan.codec != VideoCodec::Copy
        || !plan.dolby_vision
        || settings.dolby_vision != Some(true)
        || !info.video.first().is_some_and(|v| {
            v.parameter_sets_in_stream_only
                && matches!(v.dolby_vision.as_ref().and_then(|d| d.profile), Some(5 | 8))
        })
    {
        return Err("rebuilding headers requires a Dolby Vision copy");
    }
    Ok(plan)
}

/// This copy requires the helper to provide and verify a complete transport
/// index before issuing a link. Never send this plan to the ordinary muxer.
pub(crate) fn transport_copy(
    input: PathBuf,
    info: &MediaInfo,
    settings: &Settings,
    hw: Hardware,
) -> Result<Plan, &'static str> {
    let plan = make_plan(input, info, settings, hw, CopyInput::Transport)?;
    if plan.codec != VideoCodec::Copy
        || plan.fmp4
        || plan.burn.is_some()
        || settings.burn_subtitle.is_some()
        || plan.audio_filter.is_some()
        || plan.audio_codec != AudioCodec::Copy
        || plan.audio != Some(1)
        || !matches!(info.audio.as_slice(), [a] if a.index==1 && a.codec=="aac" && a.channels==Some(2))
    {
        return Err("transport copy needs H.264 with stereo AAC");
    }
    Ok(plan)
}
