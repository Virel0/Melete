Decision: Extend [library conversions](pieria-library-truehd-51.md)
to a selected DTS-HD Master Audio track with a stereo or 5.1(side)
bed. Require the same unfiltered AAC output channel count, matching
library and source metadata, 48 kHz, 16 or 24 bits and an explicit
absence of DTS:X on the fresh probe.

Send `aac:INDEX` or `aac51:INDEX` through the existing host protocol.
The helper receives byte ranges without a file name. Keep the same
session authorization, helper deadlines, output checks and first
segment preflight. Also check the last cut, if different, within the
same playlist deadline. A quiet opening can precede lossless frames
split across substreams a helper cannot decode. The two checks leave
intermediate cuts on demand. An incompatible helper leaves ordinary playback
available at preflight. A later failed cut requires reopening the
playlist.

Why: A player can often use AAC alongside copied video. Converting
the requested stream preserves the selected language and bed. Keep
lossless requests, filters, downmixes, 7.1, DTS:X, DTS core, high
resolution audio and unknown layouts on their existing routes.

Check: Set MELETE_PIERIA_REMUX to a helper with DTS-HD Master Audio
host conversion and MELETE_TEST_DTS_FIXTURES to the Pieria directory
`crates/pieria-dts/tests/files`. The test muxes synthetic XLL frames
with generated AVC and HEVC and requests both cuts in reverse order.
Repeat the chosen bed test with MELETE_PIERIA_REMUX unset to check ordinary playback.

    cargo test --offline --locked --features pieria --bin melete master_audio -- --ignored

Date: 2026-12-23
