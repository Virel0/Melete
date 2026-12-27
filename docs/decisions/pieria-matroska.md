Decision: Try the existing optional Pieria library probe on MKV. Accept
an SDR H.264 picture followed by one 48 kHz mono or stereo AAC-LC, AC-3
or FLAC track. Both must have explicit positive millisecond end times.
Require the longer track to explain the declared segment duration and
allow at most 50 ms between the two clocks. Leave extra tracks, unknown
layouts, chapters, attachments and conflicting lengths to ffprobe.

Why: Ordinary Matroska files often carry a few more audio samples than
pictures or the reverse. Melete measures playback to the end of the video,
while the overall bit rate uses the entire segment. Keep both clocks.
A short difference accommodates a frame of padding in the tested files.
An unexplained tail still needs the reference reader.

Unset MELETE_PIERIA_PROBE and restart to use only the reference reader.

Date: 2026-12-26
