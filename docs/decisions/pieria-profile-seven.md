Decision: Accept a separate dolby_vision_profile_7 capability on a library
video copy. An eligible player must decode both layers of Profile 7 in
one HEVC track. The option is independent of dolby_vision, which still
covers Profiles 5 and 8. Offline copies ignore the new capability.

Why: A player may handle the HDR10 base picture and single-layer Dolby
Vision yet fail on the enhancement layer. Keep the ordinary HDR10 path
for those players. For an explicit dual-layer copy, require the native
helper, matching stored and current metadata and a checked first fragment.
Require a dvh1 sample entry with a Profile 7 dvcC record, HDR10
compatibility ID 6 and all three flags for the base, enhancement and RPU.
Decline the request if preflight fails. A client may retry without the
capability. Never fall through to ordinary muxing on the same link.

Check: Run the following in a Linux test environment. Supply a local
indexed video-only dual-layer Profile 7 MP4 as MELETE_TEST_PROFILE_7.
Use the same compatible Pieria binary for MELETE_TEST_PIERIA and
MELETE_PIERIA_REMUX, then repeat with MELETE_PIERIA_REMUX unset.
The test checks the map, reverse fragment requests and link isolation
when enabled and rejection of the dual-layer request when disabled.

    cargo test --locked --offline --features pieria --bin melete dual_layer_profile_7 -- --ignored

Date: 2026-12-22
