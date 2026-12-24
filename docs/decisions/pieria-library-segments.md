Decision: For the pieria feature, accept an absolute MELETE_PIERIA_REMUX
path at startup. Leave it unset to keep the ordinary FFmpeg playlists.
This trial covers copied H.264 video in MPEG-TS, with copied AAC or no
audio. Keep existing library access, bitrate, guest, link and keyframe
checks. Skip conversions, filters and subtitle burn-in.

The authorized host opens the file and answers byte requests for
probe-source, keyframes-source and segment-source. Each command has
a cleared environment, a 256 MiB read budget and at most 65536 requests.
Compare the stored tracks and duration, require a usable index and
produce the first cut within an eight-second preflight. Use ordinary
playback if that fails. No path, playback link or credentials go to Pieria.
The usual probe and FFmpeg paths retain their existing access to files.

Keep at most 64 plans keyed by link hash, dropping one after an idle hour
or when room is needed. A dropped plan is made again when a part is asked
for: names come from the link, the exact file and the cuts, so a paused
player carries on. Allow three jobs and a fifteen-second slot wait. A
playlist asked for while all are taken is FFmpeg's. Reopen and check the
file identity for each part. Limit a part to 15 seconds of video,
15 seconds of work and 16 MiB of output, the helper's own limit. Aim for
6 seconds or 8 MiB, whichever is less, and leave a film to FFmpeg when its
keyframes are too far apart for that. Do not keep media between requests. After three parts in a row fail, the link's playlist is the
ordinary FFmpeg one when it's fetched again.

Why: A part's name says which file and cuts it's from, so a stale one
cannot silently select a different cut. The muxer restarts transport
packet counters for each part. Signal discontinuities explicitly and
never serve a fallback segment under a Pieria name.

Date: 2026-12-22
