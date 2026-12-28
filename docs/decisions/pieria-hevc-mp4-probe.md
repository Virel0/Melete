Decision: With MELETE_PIERIA_PROBE set, try a progressive HEVC picture
alone or followed by one mono or stereo AAC-LC mix in an MP4 library
file. Require matching durations, a zero start, distinct track IDs and
the usual MP4 language and title checks. Staged HEVC imports require
the extra checks in pieria-import-probes.md. Keep tagged music scans
on ffprobe.

Why: The existing Matroska picture checks also identify Main and Main
10 in MP4. For HDR require 10-bit limited-range BT.2020 with matching
PQ or HLG transfer. A conflicting profile, Dolby Vision, reported
HDR10+, missing parameter sets, unexplained timing or another track
sends the whole file to ffprobe. An import can decide where a file goes
and needs separate checks for language tags and the expected title.

Date: 2026-12-28
