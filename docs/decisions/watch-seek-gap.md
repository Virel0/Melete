Decision: On direct watch-only playback, a seek that fails with a
network error can use the existing gap header on the first retry check.
Require a jump of more than a quarter of a second to an unbuffered
position, playback since the previous seek and a waiting notice since
this jump from the player's private health stream. A second marked
check requires a marked 503 with Retry-After 2 in under one second.
Measure that request locally and discard the timing immediately.
Keep all six checks on the ordinary schedule, honor longer server waits
and grant no extra retries for these deferrals.

Why: Checking only access can reload the opening bytes repeatedly while
the desired piece is still absent. Ask Melete to check its current
in-memory gap without sending the position. A late notice may refer to
a superseded read, so skip buffered or consecutive jumps. Discard advice
on a new seek, stream loss, recovery or expiry. Two checks taking a
second apiece would spend a full two-second retry interval just checking.
After a slow reply reserve the next attempt for a normal reopen. A piece
arriving just after a check or a reopen can still take longer to play.
Keep access checks and cancellation in force.

Date: 2026-12-31
