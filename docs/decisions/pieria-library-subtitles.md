Decision: Allow an absolute MELETE_PIERIA_SUBTITLES executable with the
pieria feature. Keep this off by default. The normal subtitle link still
authorizes access and resolves the library file. Only embedded SubRip
and WebVTT selected for WebVTT delivery enter this path. MP4 text stays
with FFmpeg, since the trial reads its times without the edit list.

The probe and extraction share the same open source. Require every video,
audio and subtitle track where the library has it, with the same codec, and
each subtitle's title, language and flags too. Both commands
use the limited reader with a cleared environment. Give the pair five
seconds within a conversion slot. Check UTF-8, the WebVTT header,
the first cue timing line and the presence of text before caching.
Otherwise use the existing local FFmpeg converter. Serve a track FFmpeg
already converted as it is. Keep a separate cache key for this trial,
including any fallback output, with a number raised when its output changes.
Pieria reads a little of every cluster, so a long Matroska film can pass the
read limit and stay with FFmpeg.

Why: A wrong subtitle can be hard to spot after caching. Turning off the
trial restores the ordinary cache. This leaves sidecars, styled originals,
picture subtitles and offline conversion alone.

Date: 2026-12-22
