Decision: Compare recent changes in the torrent percentage on the
Downloads page with the remaining viewing time. Show a warning when
the projection runs over by more than 15% plus ten seconds. If there
is no progress for 30 seconds, warn even without a known duration.
Only an explicit startup check may increase its target to 45 seconds.
The 90-second extension still requires another click.

Why: A remote server can deliver the beginning of a video much faster
than it downloads the rest. Whole-torrent progress may include other
files or pieces far ahead of the player. Only the continuous browser
buffer counts as playable. A warning can be conservative for packs.

Use the existing page refresh. Keep up to one minute of percentages
in the current player. Require three samples spanning 20 seconds.
Ignore invalid values and reset on regression or gaps over 25 seconds.
No extra requests, playhead reports, stored history or source changes.

Date: 2026-12-23
