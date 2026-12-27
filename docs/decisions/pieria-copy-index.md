Decision: For a build with the `pieria` feature, an absolute path to a trusted
matching CLI in `MELETE_PIERIA_COPY_INDEX` enables Pieria on ordinary library
copy-index cache misses. This switch is off by default. An absolute
`MELETE_PIERIA_KEYFRAMES` runs the existing comparison instead. To restore
the original indexing path unset the new variable and restart. This
also clears in-memory indexes. Keep FFprobe available.

Try MP4 and M4V files containing a single progressive AVC or HEVC video
starting at zero. Other streams must be audio. Require a complete stream
clock matching the requested duration, a known reorder count and explicit
decode times. The index must agree with the media report. A keyframe
straddling a segment target in presentation and decode time goes to
FFprobe. Keep the existing 30-second gap limit. Other containers, missing
fields, Dolby Vision, uncertain seeks, a busy reader, a timeout or any
failure all leave the copy decision with FFprobe.

Melete opens one local file and serves [bounded reads](pieria-media-source.md)
for the media report and keyframes from the same handle. The CLI receives
the file length, requested bytes and stream number. Metadata can be
present in these bytes. The host clears the child environment and records
only timing and a fixed outcome for the attempt. Allow two concurrent
attempts and five seconds for each pair of commands before fallback.

Why: A copied playlist has to start on the same pictures and audio packets
even after a seek. FFmpeg adjusts seeks for reorder delay on any video
stream. An index of just one stream in a multi-video file cannot tell us
how the other streams would affect the seek.

Date: 2026-12-26
