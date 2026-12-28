Decision: Try the optional Pieria library probe on MKV with one video
followed by one or two 48 kHz audio tracks and up to sixteen SubRip
or ASS tracks. The sound and text tracks may be interleaved. Keep
the original file indexes, including a mix that follows a translation.
If any track fails, pass the entire file to ffprobe. The optional staged
video import check requires an actual MP4 report even if the proposed
name ends in MP4 or M4V.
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
between the earliest and latest audio or video ends. The latest must
account for the segment. The picture track determines playback length.
Require each text track to end by the video end. Preserve track order,
language, title, forced and default flags. Decline repeated track numbers,
extra tracks, chapters, attachments and conflicting clocks. Audio
track titles can distinguish commentary or a dub, and subtitle titles
can identify signs-only translations. Allow up to 256 bytes without
control characters on both. Keep the existing limits on video titles.
Do not log titles, tags or the report.

Why: Ordinary Matroska files often carry a few more audio samples than
pictures or the reverse. Melete measures playback to the end of the video,
while the overall bit rate uses the entire segment. Keep both clocks.
An unexplained tail still needs the reference reader. Multilingual
releases can place a translation before a dub. Counting sound and text
separately keeps both bounded without assuming a particular order.

Unset MELETE_PIERIA_PROBE and restart to use only the reference reader.
For the generated comparison set MELETE_TEST_PIERIA to a trusted absolute
CLI path and run with FFmpeg, libx265 and ffprobe available.

    cargo test --locked --features pieria --bin melete compare_generated_matroska_ -- --ignored

Date: 2026-12-27
