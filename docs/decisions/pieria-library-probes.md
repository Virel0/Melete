Decision: With the pieria feature, set MELETE_PIERIA_PROBE to the
absolute path of a trusted Pieria CLI supporting probe-source for new
library probes, including a missing probe on first play. The comparison
setting takes precedence. Try for up to five seconds within the same
one-minute probe deadline. Use ffprobe for errors or incomplete answers.
Only admit simple SDR H.264 and AAC-LC in MP4 or a single FLAC track.
Require common mono or stereo layouts for audio, matching durations,
a zero start, and no chapters or attachments. Decline a track with a
title, or a language that isn't a three-letter code, since ffprobe reads
those tags differently. Tagged probes, as music scans use, keep using
ffprobe. Unset the variable and restart to return to ffprobe for new
probes. Existing stored results survive that change.

An MP4 can report a three-letter language and still disagree with
ffprobe. Its extended language can say English while the media header
says French. For an otherwise supported MP4, use the same bounded
header check as staged imports. Inspect the container identified by
the helper even if the file or a vetted library link has a different
extension. Keep the same descriptor and five-second deadline.

Leave extended tags, fragmented movies and uncertain headers to
ffprobe. The extra check reads at most 128 box headers of at most
16 bytes each and skips media payloads. Comparison mode still checks
the original helper answer. Existing library entries are unchanged.

Why: Limit the first switch to formats with tested field agreement.
A timeout, a malformed report or an unsupported track should never
mark an otherwise readable file as bad.

Date: 2026-12-28
