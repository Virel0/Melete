//! The encoders that run on the processor: x264, x265 and SVT-AV1.

use super::VideoCodec;

/// Whether this processor has AVX: Intel's Celerons and Atoms had none until 2021 or so.
/// Processors that aren't x86 have code of their own, and count as having it.
pub(super) fn has_avx() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::is_x86_feature_detected!("avx");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// The encoder for `codec` and its settings, on a processor with AVX or without.
pub(super) fn software_encoder(codec: VideoCodec, avx: bool) -> Vec<&'static str> {
    // Plain HDR10, as from NVENC, rather than Dolby Vision metadata carried over.
    const PLAIN_HDR: [&str; 2] = ["-dolbyvision", "0"];
    match codec {
        VideoCodec::Hevc => {
            let mut args = vec!["-c:v", "libx265", "-preset", "veryfast"];
            args.extend(["-forced-idr", "1"]);
            args.extend(PLAIN_HDR);
            args.extend(["-x265-params", "log-level=error"]);
            args
        }
        VideoCodec::Av1 => {
            let mut args = vec!["-c:v", "libsvtav1", "-preset", "10"];
            args.extend(PLAIN_HDR);
            // SVT-AV1 crashes on an x86 processor without AVX unless it's kept to its plain
            // code, which is slower but works.
            if !avx {
                args.extend(["-svtav1-params", "asm=c"]);
            }
            args
        }
        VideoCodec::H264 | VideoCodec::Copy => vec!["-c:v", "libx264", "-preset", "veryfast"],
    }
}
