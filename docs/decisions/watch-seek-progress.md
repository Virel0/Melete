Decision: For watch-only playback, count forward playback between seeks
toward the existing ten-second retry reset. Use the last observed position
before each jump. Keep only the running duration in the current player.
Drop it on pause, starvation, reload or reset. Keep refill estimates and
gap checks specific to the current position.

Why: A viewer who watched several short stretches after a stall could
inherit a long delay on a new missing piece. Counting a jump itself would
let repeated seeking renew retries without any successful playback. Using
the last time update may miss a fraction of a second at each jump but
avoids counting the distance skipped. No playhead data leaves the player
for this calculation.

Date: 2026-12-30
