Decision: Extend [TrueHD library conversion](pieria-library-truehd.md)
to a 48 kHz 5.1 bed when the existing plan asks for six-channel AAC,
keeps the video and has no filters. Use the same stored and freshly
reported 5.1(side) layout, 16 or 24 bits and explicit absence of Atmos.
Require normal video headers and the same track throughout.

Send `aac51:INDEX` on every host request. Require six channels in
the AAC configuration 6 speaker positions on the map or each transport
segment, and two track runs on converted MP4 fragments. A helper missing
this mode fails preflight and leaves ordinary playback available.
The existing authorization, permit and deadline checks still apply.

Why: A player may accept 5.1 AAC even when it cannot decode TrueHD.
The track's channel count alone cannot identify each speaker. This
lossy conversion never replaces a requested lossless copy, a stereo
downmix or any of the existing dialogue and loudness filters. Keep
7.1, Atmos, unclear layouts and other conversions on their current paths.

Check: Use a Pieria helper with TrueHD speaker reporting and the
six-channel host option. The tests use FFmpeg's experimental TrueHD
encoder to generate one frequency per speaker, then decode cuts in
reverse order and measure each tone.

Date: 2026-12-22
