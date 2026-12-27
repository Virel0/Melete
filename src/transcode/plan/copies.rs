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

/// This copy requires the helper to check the transport and proposed cuts
/// before issuing a link. Never send this plan to the ordinary muxer.
pub(crate) fn transport_copy(
    input: PathBuf,
    info: &MediaInfo,
    settings: &Settings,
    hw: Hardware,
) -> Result<Plan, &'static str> {
    let plan = make_plan(input, info, settings, hw, CopyInput::Transport)?;
    if plan.codec != VideoCodec::Copy
        || plan.burn.is_some()
        || settings.burn_subtitle.is_some()
        || plan.audio_filter.is_some()
        || plan.audio_codec != AudioCodec::Copy
        || plan.audio != Some(1)
        || !matches!(info.audio.as_slice(), [a] if a.index==1 && a.codec=="aac"
            && a.channels==Some(plan.channels)
            && if plan.fmp4 {transport_layout(plan.channels,a.channel_layout.as_deref())} else {plan.channels==2})
    {
        return Err("transport copy needs supported video and a compatible AAC layout");
    }
    Ok(plan)
}

// AAC configurations 1 to 6 have a direct channel-count mapping. Reject
// same-size alternatives such as quad or 2.1 and all configuration elements.
fn transport_layout(channels: i64, layout: Option<&str>) -> bool {
    matches!(
        (channels, layout),
        (1, Some("mono"))
            | (2, Some("stereo"))
            | (3, Some("3.0"))
            | (4, Some("4.0"))
            | (5, Some("5.0"))
            | (6, Some("5.1"))
    )
}

#[cfg(test)]
mod tests {
    use super::transport_layout;

    #[test]
    fn m2ts_copy_requires_the_declared_aac_speaker_layout() {
        for (i, name) in ["mono", "stereo", "3.0", "4.0", "5.0", "5.1"]
            .into_iter()
            .enumerate()
        {
            let n = i as i64 + 1;
            assert!(transport_layout(n, Some(name)));
            assert!(!transport_layout(n, None));
            assert!(!transport_layout(n + 1, Some(name)));
        }
        for (n, name) in [
            (3, "2.1"),
            (4, "quad"),
            (5, "5.0(side)"),
            (6, "5.1(side)"),
            (8, "7.1"),
        ] {
            assert!(!transport_layout(n, Some(name)));
        }
    }
}
