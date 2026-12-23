Decision: With the pieria feature and MELETE_PIERIA_REMUX enabled, allow
a copied video plan to use Pieria for a stereo AAC conversion of one
48 kHz stereo TrueHD track. Require the same complete audio metadata
from the library record and the freshly opened source. Require a plain
stereo bed, 16 or 24 bits, an explicit absence of Atmos and no filters.
Keep downmix, dialogue, loudness, other channel counts, lossless outputs,
subtitle burn-in, scaling and tone mapping on their existing paths.

Pass only aac:INDEX in the audio argument of each host command. Check
the AAC codec, 48 kHz rate and two channels in each transport segment
or in the initialization map. Require two runs in each converted MP4
fragment. Keep the original authorization, source identity, work limits
and first-cut checks, and convert the last cut too before handing out a
playlist, as a later passage can fail where a quiet opening doesn't. An older helper or a disagreement during preflight
leaves the ordinary playlist available. After playback starts a failed
cut still requires reopening the playlist.

Why: The existing audio plan already accounts for player capabilities
and user settings. A normalized stereo mix can differ audibly from the
filters selected for surround audio, so this change leaves those filters
intact. Selecting the same stream number on every request also prevents
an unsupported track from being replaced with another language.

Check: Use a Pieria executable with both TrueHD speaker reporting and
the host AAC option. The integration tests generate both AVC and HEVC
video with stereo TrueHD using FFmpeg's experimental encoder.

    cargo test --locked --offline --features pieria --bin melete stereo_truehd -- --ignored

Date: 2026-12-22
