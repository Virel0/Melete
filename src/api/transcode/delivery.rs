//! Share copy eligibility between link creation and every authenticated request.
use super::*;

// While no helper is set, a build with the pieria feature answers as one without it.
// The second result forbids all fallback paths, including ordinary
// segment names requested directly without first opening a playlist.
pub(super) fn plan(
    state: &TranscodeState,
    path: PathBuf,
    media: &MediaInfo,
    settings: &Settings,
) -> Result<(transcode::Plan, bool), ApiError> {
    let hw = state.transcoder.hardware();
    // Like the other Dolby Vision settings, it says nothing about converted video.
    if settings.video_codec == Some(VideoCodec::Copy)
        && let Some(mode) = settings.dolby_vision_fallback
    {
        #[cfg(feature = "pieria")]
        if state.remux.is_on() {
            return transcode::vision_copy(path, media, settings, hw, mode)
                .map(|p| (p, true))
                .map_err(unprocessable);
        }
        let _ = mode;
        return Err(unprocessable("Dolby Vision fallback requires native remux"));
    }
    if settings.video_codec == Some(VideoCodec::Copy)
        && settings.dolby_vision_profile_7 == Some(true)
        && media
            .video
            .first()
            .and_then(|v| v.dolby_vision.as_ref()?.profile)
            == Some(7)
    {
        #[cfg(feature = "pieria")]
        if state.remux.is_on() {
            return transcode::dual_layer_copy(path, media, settings, hw)
                .map(|p| (p, true))
                .map_err(unprocessable);
        }
        return Err(unprocessable(
            "dual-layer Dolby Vision requires native remux",
        ));
    }
    #[cfg(feature = "pieria")]
    if state.remux.is_on()
        && settings.video_codec == Some(VideoCodec::Copy)
        && media.container.as_deref() == Some("mpegts")
    {
        return transcode::transport_copy(path, media, settings, hw)
            .map(|p| (p, true))
            .map_err(unprocessable);
    }
    #[cfg(feature = "pieria")]
    if state.remux.is_on()
        && settings.video_codec == Some(VideoCodec::Copy)
        && settings.dolby_vision == Some(true)
        && settings.burn_subtitle.is_none()
        && media
            .video
            .first()
            .is_some_and(|v| v.parameter_sets_in_stream_only)
    {
        return transcode::rebuilding_headers(path, media, settings, hw)
            .map(|p| (p, true))
            .map_err(unprocessable);
    }
    transcode::plan(path, media, settings, hw)
        .map(|p| (p, false))
        .map_err(unprocessable)
}

// Validate the native index and first cut before issuing a link when
// the ordinary muxer cannot supply the required copy.
pub(super) async fn check(
    state: &TranscodeState,
    file: &LoadedFile,
    media: &MediaInfo,
    settings: &Settings,
) -> Result<(), ApiError> {
    let (copy, native_only) = plan(state, PathBuf::new(), media, settings)?;
    if copy.codec == VideoCodec::Copy {
        let video = resolve(&file.root, &file.rel_path).await?;
        if !native_only || copy.dolby_vision {
            keyframes_of(state, file, &video, media).await?;
        }
        if native_only {
            #[cfg(feature = "pieria")]
            {
                let mut copy = copy;
                copy.input = video;
                state.remux.check_required_copy(file, &copy).await?;
            }
            #[cfg(not(feature = "pieria"))]
            return Err(unprocessable("native remux is disabled"));
        }
    }
    Ok(())
}

pub(super) fn unavailable(copy: &transcode::Plan) -> ApiError {
    unprocessable(if copy.dolby_vision || copy.vision_fallback.is_some() {
        "native Dolby Vision copy unavailable, request hevc or h264"
    } else {
        "could not verify transport cuts, ask for hevc or h264"
    })
}
