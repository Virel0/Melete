Decision: Extend the opt-in HEVC library route to a copied single-layer
Dolby Vision track only when the player explicitly advertises Dolby
Vision support. The stored and freshly read video must agree. Accept
Profile 5 without a fallback, 8.1 with HDR10 and 8.4 with HLG. Check the
dvh1 description in the initialization map, including the codec record,
profile, base compatibility, RPU flag and absence of an enhancement layer.
Pass --dolby-vision on both init-source and every fragment-source request.
Keep the 1 MiB initialization limit, 32 MiB host read limit and original
timeouts. Allow 24 MiB for a Dolby Vision fragment. Other fragments keep
the 16 MiB limit.

Why: Profile 5 needs its metadata for correct colours. Labelling that
track in the copy plan alone cannot establish that a player supports it.
The current client setting covers Profiles 5 and 8. Profile 7 needs a
separate indication that the player can handle a second layer, so it
continues to use the existing base-layer path. Audio conversion, filtering
and subtitle burn-in also stay on the existing path. A failed preflight
leaves the original playlist available.

Check: With a compatible Pieria executable in MELETE_PIERIA_REMUX and
the absolute path to a short, indexed, video-only Profile 8.1 MP4 in
MELETE_TEST_DOLBY_VISION, run the following offline test. It also checks
reverse requests and access after sign-out.

    cargo test --locked --offline --features pieria --bin melete dolby_vision_requires_a_capable_player -- --ignored

Date: 2026-12-22
