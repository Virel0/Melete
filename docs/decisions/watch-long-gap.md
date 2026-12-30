Decision: Space the fifth and sixth watch-only checks 60 and 120 seconds
after the previous failure when both early probes confirmed a pending
piece, all later checks led to reopens and playback has yet to advance
a second after a reopen. The usual delays are 30 and 45 seconds. Keep
the check and reload limits, per-request deadline and cancellation
controls. Never expand the server's piece map or tell it the position.

Why: An ordinary HEAD can succeed while an opening read still cannot
pass a hole in the download. Reopening the same video quickly over and
over can spend all six checks before the piece arrives. The slower
schedule covers 210 seconds of timer delays in place of 105, without
more traffic. It can wait longer than necessary if the piece arrives
early. A failed check, seek away or renewed playback keeps the usual
pace. A denied login still stops recovery immediately.

Date: 2026-12-30
