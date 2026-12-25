Decision: On [opted-in AVC library copies](pieria-avc-seven-one.md)
ask Pieria for `keyframes-source STREAM --avc-idr`. Choose HLS
boundaries from this index and keep the ordinary command for all
other playback. Keep the existing reader and all time, byte and
authorization limits. An older helper without the option, a missing
index or a gap exceeding the allowed interval leaves the ordinary
playlist available during preflight.

Why: Matroska can mark an I picture as a keyframe even though other
pictures in its open group still need earlier references. Starting on
an IDR lets each cut decode alone. The original video stays intact.
A later damaged or oversized fragment can still require reopening the
playlist.

Check: Run the existing DTS-HD Master Audio playback test with a helper
supporting the option. The generated open-GOP clip has a cue at six
seconds and its next IDR at eight. The two cuts must decode in reverse
request order. Repeat without the helper to exercise fallback.

Date: 2026-12-23
