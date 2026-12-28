Decision: Request a provisional schedule for M2TS sources above 12 MiB
and at most 64 GiB. Keep the complete short-clip index for smaller
files and preserve the existing opt-in, selected tracks and host limits.

Why: A full movie scan exceeds the playback budget. Check the helper
response against the authorized video duration, including up to one
lead-in frame of 48 kHz AAC. Require a regular bounded cadence. Before
issuing a link, check the middle and final cuts within the same deadline
as the opening cut. The helper seeks and checks each requested range
independently, using only the authorized source.

A damaged or irregular group elsewhere can still stop playback. If
verification fails, explicit copy can be refused and the client may
request re-encoding. Never fall through to an unchecked copy. Older
helpers cannot opt into this route by returning an ordinary index.

Accept the alternating transport intervals of an odd number of pictures
at 24000/1001 or 60000/1001 fps. Count each picture as 15015 or 6006
quarter ticks respectively. If intervals differ beyond nanosecond rounding,
recover the frame count from the first one. Derive every boundary from
that same count and the original audio lead. Refuse cumulative drift,
a shifted point or a tail longer than the projected group. All byte,
duration and per-cut checks remain in effect. An older helper can
decline this request as before.

Check: Generate an oversized transport, fetch its final, opening and
middle cuts, decode both tracks and revoke access. Repeat with no
native helper and check for a refusal.

Date: 2026-12-28
