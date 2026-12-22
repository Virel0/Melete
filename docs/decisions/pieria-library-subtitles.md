Decision: Allow an absolute MELETE_PIERIA_SUBTITLES executable with the
pieria feature. Keep this off by default. The normal subtitle link still
authorizes access and resolves the library file. Only embedded SubRip,
WebVTT and MP4 text selected for WebVTT delivery enter this path.

The probe and extraction share the same open source. Require a match on
the stored stream index, codec, title, language and flags. Both commands
use the limited reader with a cleared environment. Give the pair five
seconds within a conversion slot. Check UTF-8, the WebVTT header,
the first cue timing line and the presence of text before caching.
Otherwise use the existing local FFmpeg converter. Keep a separate
versioned cache key for this trial, including any fallback output.

Why: A wrong subtitle can be hard to spot after caching. Turning off the
trial restores the ordinary cache. This leaves sidecars, styled originals,
picture subtitles and offline conversion alone.

Date: 2026-12-22
