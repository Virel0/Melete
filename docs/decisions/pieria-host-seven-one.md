Decision: Request aac71:INDEX when copying HEVC library video into
fragmented MP4 with an unfiltered eight-channel AAC output. Keep the
usual plan unless the selected TrueHD or DTS-HD Master Audio bed is
48 kHz, 16 or 24 bits, explicitly 7.1, and free of Atmos or DTS:X.
Check both the stored track and a fresh probe. Use the same option
for the map and every fragment. The native helper must successfully
process a first cut and, for DTS-HD MA, the last cut as well.

Why: Wide and overhead layouts may also contain eight channels. For
an ordinary 7.1 bed retain the distinction between the side and rear
pairs. Require an initialization map with exactly one AAC track, eight
channels and explicit configuration 12. The probe alone can also report
7.1 for configuration 7, which some players interpret as wide. MPEG-TS
ADTS cannot carry configuration 12. Leave AVC and mismatched helpers
on the existing delivery path. AAC is lossy and does not retain objects.

Check: Set MELETE_TEST_PIERIA and MELETE_PIERIA_REMUX to the same tested
helper, including TrueHD speaker reporting. Set MELETE_TEST_DTS_FIXTURES
to Pieria's crates/pieria-dts/tests/files directory with xll-71.dtshd.
Check the native fragments and sign-out, then unset MELETE_PIERIA_REMUX
and repeat to check fallback.

    cargo test --locked --offline --features pieria --bin melete master_audio_uses_the_chosen -- --ignored

Date: 2026-12-23
