Decision: Keep the six-second refill limit the first time a direct download
preview runs out of video. On a repeat stall, allow up to twelve seconds
in total while the playable buffer grows. End the extra wait at the target
or two seconds after the last quarter-second of growth at the chosen speed.
If two advances in a row beat playback by at least a quarter, resume with
three seconds in hand at that speed. Count only the continuous range at
the playhead. Keep the same retry timer and the same controls to resume
early or stay paused.

Why: A slow transfer can keep missing the higher target after a stall.
Starting with the same small reserve each time interrupts the viewer again
a few seconds later. Giving a growing buffer more time can mean fewer
interruptions, though individual waits can be longer. Progress events alone
say little about missing pieces. Measure growth in the open player without
sending a position or making extra checks.

Date: 2026-12-29
