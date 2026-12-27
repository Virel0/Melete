//! HDR to SDR on the CPU.

use super::*;

/// jellyfin-ffmpeg's HDR to SDR on the CPU, and plain ffmpeg's.
const TONEMAPX: &str = "tonemapx=tonemap=bt2390:desat=0:peak=100:t=bt709:m=bt709:p=bt709:r=tv";
const TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv";

/// HDR to SDR on the CPU. Dolby Vision with no HDR10 picture (profile 5) needs its metadata
/// applied, which only `tonemapx` does; everything else keeps zscale's tone mapping.
pub(super) fn software_tonemap(plan: &Plan, abilities: Abilities) -> &'static str {
    if plan.dolby_vision_only {
        quick_tonemap(abilities)
    } else {
        TONEMAP
    }
}

/// HDR to SDR on the CPU by the quicker `tonemapx` where there is one.
pub(super) fn quick_tonemap(abilities: Abilities) -> &'static str {
    if abilities.tonemapx {
        TONEMAPX
    } else {
        TONEMAP
    }
}
