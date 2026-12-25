Decision: Accept dolby_vision_fallback on a library video copy.
Keep existing requests unchanged. Ignore this preference for converted
video and offline copies. Reject a simultaneous request to preserve both layers and reject
incompatible source and player combinations.

- profile_8_1 requires dolby_vision true and single-track Profile 7 with
  an HDR10 base. Require a dvh1 map carrying a single-layer Profile 8
  dvvC record with compatibility 1.
- base accepts an HDR10 picture from Profile 7 or 8, or HLG from
  Profile 8. Require hvc1 with matching colour information and no Dolby
  Vision configuration. Profile 5 has no compatible base.

Why: A player can support single-layer Dolby Vision or HDR without
handling both layers. Either request discards enhancement detail.
Neither produces SDR. Leave that choice with the player. Require the
same option on the initialization map and all fragments. Check the map
and first fragment before issuing the link. If unavailable, reject
the request. Never silently change the picture on an existing link.

Check: Use a compatible Pieria executable as MELETE_TEST_PIERIA and
MELETE_PIERIA_REMUX. Set MELETE_TEST_PROFILE_7 and MELETE_TEST_DOLBY_VISION
to local indexed single-track Profile 7 and 8.1 video-only MP4s with
independently signalled HDR10. Repeat with MELETE_PIERIA_REMUX unset.

    cargo test --locked --offline --features pieria --bin melete vision_fallback_links -- --ignored

Date: 2026-12-23
