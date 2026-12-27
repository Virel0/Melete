Decision: When Pieria already handles copied library video, allow its
stereo AAC conversion of a plain 5.1(side) or 7.1 TrueHD or DTS-HD
Master Audio track. Require the normal stereo filter exactly, 48 kHz,
16 or 24 bits, matching stored and freshly probed metadata and an
explicit absence of Atmos or DTS:X. Keep dialogue compression, loudness
levelling, other filters and lossless outputs on their existing routes.

Send only `aac-mix51:INDEX` or `aac-mix71:INDEX` as the audio selector.
The number identifies the input bed. Check for stereo AAC at 48 kHz
in each transport segment or the initialization map. Use the usual
first and last cut checks and leave the ordinary route available when
an older helper declines the request. The existing limits, sign-out
checks and restrictions on rebuilding headers still apply.

Why: Stereo players can use the copied video even when a lossless track
has more speakers. The normal mix keeps the centre level at 1, surrounds
at 0.707 and LFE at 0.316 before scaling to prevent clipping. The older
stereo request uses different weights. A separate request keeps these
levels explicit without passing filter text or a path to the helper.

Check: With a helper supporting both new selectors, set MELETE_TEST_PIERIA
and MELETE_PIERIA_REMUX to that executable. Set MELETE_TEST_DTS_FIXTURES
to the synthetic fixtures in Pieria's crates/pieria-dts/tests/files.
Run the ignored tests for surround_truehd_stereo_mix and
master_audio_uses_the_chosen_bed with the pieria feature.

Date: 2026-12-25
