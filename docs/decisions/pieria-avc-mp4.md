Decision: Allow indexed MP4 input for the existing
[AVC library playlist](pieria-avc-idr.md). Keep the player opt-in,
fresh probe, exact 7.1 layout checks and limits on each authorized
read. Require the helper to return independent IDR entry points and
a valid AVC and 7.1 AAC initialization map. Keep the existing ordinary
plan available until preparation succeeds.

Why: A player may need 7.1 AAC for an AVC movie already in MP4.
Pieria can use its sync table and edits without making a temporary
Matroska copy. The MPEG-TS fallback remains available to older
players and when the helper cannot remux this input.

Check: Run the DTS-HD Master Audio library test with and without
the helper. The MP4 case uses B pictures and an open group at six
seconds. Request the two cuts in reverse order, decode both tracks,
and check that sign-out revokes access.

Date: 2026-12-23
