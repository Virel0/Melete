Decision: Extend the opt-in MELETE_PIERIA_REMUX route to copied HEVC
with SDR, HDR10 or HLG and copied AAC, AC-3, E-AC-3 or no audio. Require
a matching library probe, an indexed timeline and a successful map and
first cut in the same eight-second preflight. Keep Dolby Vision,
conversions, filters and subtitle burn-in on existing paths.

The host opens the source and serves bounded reads to init-source and
fragment-source. Store only a plan and up to 1 MiB of initialization data
for each of the 64 links. Key the map and fragments to the playlist
generation and recheck link access and the opened file on every request.
A fragment carries its one-based sequence even after a seek. Require the
expected box order, lengths and sequence. Keep the 16 MiB output cap.
After three failed cuts in a row, reopen the playlist for ordinary FFmpeg delivery.

Why: HEVC needs an initialization map and a continuous decode timeline.
Targeting about 8 MiB per cut leaves room for bitrate peaks. Choosing a
nearby earlier keyframe can keep a high-bitrate segment under the limit.
Reusing the checked initialization data avoids rebuilding a different map
on a seek. The player must follow the relative names in its playlist.

Date: 2026-12-22
