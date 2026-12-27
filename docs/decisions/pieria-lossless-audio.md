Decision: Extend the [optional library probe](pieria-library-probes.md)
to a single ALAC track in MP4 and to high-rate FLAC. Accept 16 or 24 bits,
mono centre or a front pair, at 44.1, 48, 88.2, 96, 176.4 or 192 kHz.
Keep the one-track and zero-start rules and require a whole sample
clock for the new cases. Leave tagged music scans and other probes as
they are. Disable MELETE_PIERIA_PROBE and restart to revert.

Why: Sample entries alone can misstate high rates. The helper must
identify the speakers from the ALAC setup before a track can pass.
Older helpers leave them unknown and fall back. The stored file bit
rate uses the same open descriptor's length and the duration rounded
to microseconds, as ffprobe does. A nanosecond denominator can otherwise
make a valid lossless file appear to have a different rate.

Check: Set MELETE_TEST_PIERIA to an absolute Pieria CLI path with the
ALAC setup reader. The opt-in test compares generated 96 kHz FLAC
and Apple Lossless files without permitting a fallback.

    cargo test --locked --features pieria --bin melete native_lossless_matches_the_reference -- --ignored

Date: 2026-12-26
