Decision: When a player explicitly requests Dolby Vision copying, let
the opt-in Pieria route recover HEVC headers stored only in the stream.
Require matching probes, a supported single-layer profile and no audio
conversion or filters. Use the same concurrency and read limits when
checking the map and first fragment before issuing a link and when
opening its playlist. The rebuilt map must list the video, sequence
and picture parameter sets. If native preparation or a later request fails,
refuse ordinary copy delivery for this source.

Why: Two MP4 files had an empty parameter set list in hvcC and complete
headers at the first sync sample. Ordinary copying could send an empty
configuration to the player. The original checks still apply to all
ordinary copies, including direct requests for individual fragments.

Check: Run the ignored in_band_vision_never_falls_through_to_ordinary_copy
test with MELETE_TEST_IN_BAND pointing at a short, indexed Profile 5 or
8.1 MP4 carrying its HEVC headers in the stream and MELETE_PIERIA_REMUX
pointing at an absolute executable path. The fixture can be silent or
carry an E-AC-3 track.

Date: 2026-12-22
