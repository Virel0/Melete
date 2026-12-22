Decision: For the pieria feature, accept an absolute MELETE_PIERIA_REMUX
path at startup. Leave it unset to keep the ordinary FFmpeg playlists.
This trial covers copied H.264 video in MPEG-TS, with copied AAC or no
audio. Keep existing library access, bitrate, guest, link and keyframe
checks. Skip conversions, filters and subtitle burn-in.

The authorized host opens the file and answers byte requests for
probe-source, keyframes-source and segment-source. Each command has
a cleared environment, a 32 MiB read budget and at most 4096 requests.
Compare the stored tracks and duration, require a usable index and
produce the first cut within an eight-second preflight. Use ordinary
playback if that fails. No path, playback link or credentials go to Pieria.
The usual probe and FFmpeg paths retain their existing access to files.

Keep at most 16 plans keyed by link hash, pruning idle plans after
five minutes on the next lookup. Allow two jobs and a five-second slot
wait. Reopen and check the file identity for each part. Limit a part
to 15 seconds of video, 15 seconds of work and 16 MiB of output.
Do not keep media between requests. Fetch the playlist again after
a later failure to get the ordinary FFmpeg playlist.

Why: A playlist carries a random generation so a stale segment name
cannot silently select a different cut. The muxer restarts transport
packet counters for each part. Signal discontinuities explicitly and
never serve a fallback segment under a Pieria name.

Date: 2026-12-22
