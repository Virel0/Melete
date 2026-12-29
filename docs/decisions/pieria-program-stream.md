Decision: Match the pinned Pieria report types to the helper revision
that includes MPEG program streams. The optional comparison maps
MpegPs to ffprobe's mpeg. Keep the exhaustive match so the next new
container also receives an explicit review. This makes no change to
which files can supply native scan, import or playback decisions.

Why: An older reader can reject new container names even when the
schema number has not changed. A program stream and a transport
stream have different format names and different seek requirements.

Check: Compare a generated MPEG-2 program stream with ffprobe. Keep
program streams out of both fast probe paths even if a report
otherwise resembles a supported MP4.

Date: 2026-12-28
