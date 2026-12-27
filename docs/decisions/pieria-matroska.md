Decision: Try the optional Pieria library probe on MKV with one video
followed by one 48 kHz audio track, then up to two SubRip or ASS tracks.
Keep the existing H.264 limits. Allow 4:2:0 HEVC Main at 8 bits and
Main 10 at 10 bits when the profile name and number agree. For HDR
require Main 10, BT.2020 primaries, a limited-range non-constant
BT.2020 matrix and matching PQ or HLG transfer. Leave Dolby Vision,
HDR10+ and streams missing their parameter sets to ffprobe.

Allow mono or stereo AAC-LC, AC-3 or FLAC. For surround require an
exact mask for 5.1 AAC-LC, 5.1(side) AC-3 or 7.1 AAC-LC. Decline
wide AAC and surround FLAC. In generated FLAC examples the same
mask described both 5.1 and 5.1(side), and the same eight-channel mask
could describe 7.1 or 7.1(wide-side). The channel count cannot settle
which speaker layout to store.

Require explicit positive millisecond end times. Permit at most 50 ms
between video and audio. The longer track must account for the segment.
Require each text track to end by the video end. Preserve track order,
language, title, forced and default flags. Decline repeated track numbers,
extra tracks, chapters, attachments and conflicting clocks. A text
track title can identify signs-only subtitles. Allow up to 256 bytes
without control characters. Keep the existing limits on other titles.
Do not log titles, tags or the report.

Why: Ordinary Matroska files often carry a few more audio samples than
pictures or the reverse. Melete measures playback to the end of the video,
while the overall bit rate uses the entire segment. Keep both clocks.
An unexplained tail still needs the reference reader.

Unset MELETE_PIERIA_PROBE and restart to use only the reference reader.
For the generated comparison set MELETE_TEST_PIERIA to a trusted absolute
CLI path and run with FFmpeg, libx265 and ffprobe available.

    cargo test --locked --features pieria --bin melete compare_generated_matroska_tracks -- --ignored

Date: 2026-12-26
