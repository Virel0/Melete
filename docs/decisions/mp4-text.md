Decision: Allow embedded MP4 text (`mov_text`) on the opt-in
[subtitle path](pieria-library-subtitles.md). Ask for
`subtitles-source STREAM --to webvtt --mp4-timeline` only on these
tracks. Require the same track agreement, WebVTT checks, slot, time
and byte limits as for SubRip. A compatible helper supports plain
text with a leading delay, otherwise use the ordinary FFmpeg path.
Keep serving any existing ordinary cache entry.

Why: A leading empty edit delays every cue. Older helpers ignore
these edits on a plain WebVTT request, but decline the extra option.
Never retry MP4 without the option. The helper receives ranges from
the same open file and never receives the library path.

Date: 2026-12-26
