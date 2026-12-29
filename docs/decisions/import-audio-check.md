Decision: A Linux server built with the pieria feature can opt into
a short audio check by setting MELETE_PIERIA_AUDIO_CHECK to the absolute
path of a trusted local Pieria executable supporting audio-check.
Unset it and restart to disable checks. By default no process runs.

After normal verification accepts a single newly staged, non-extra
video with no files set aside, sample the first audio stream from
presentation time zero for up to 30 seconds. A series pack, already
placed video or busy slot is skipped. There is one slot and a five
second timeout. A missing helper, unavailable /proc, unsupported codec,
bad exit, timeout or report over 128 KiB cannot change the decision.

The server opens the part as a regular file without following a final
symlink. The child receives it on standard input and reopens that
descriptor through /proc/self/fd/0. No download name or credentials
are passed in arguments or environment. The helper has access to the
whole open file. The sample window limits analysis, not file access.

Why: A listener may want to check a sudden jump, brief mute, repeated
sound or an apparent timeline issue. A loud recording can also be
intentional. At info level record only the earliest cue kind and time
in milliseconds when present and the decoder's partial damage count.
No cue and no reported damage produces no entry. The log omits titles,
paths, sample data, raw reports and request context. It does not grade
a release. Quiet introductions, timestamps starting after the window,
later glitches and other audio tracks can escape this check.

Check: Use generated media and a trusted helper with MELETE_TEST_PIERIA.
Run the transfer::verify::audio:: tests with --include-ignored.

Date: 2026-12-28
