Decision: For a completed SFTP preview larger than 256 KiB, read 64 KiB
before sending a successful response. If that takes at least 125 ms, try
128 KiB on the next body poll. If doubling the bytes adds at most 25% to
the wait, resume full blocks. Otherwise stay at 128 KiB until two quick
reads indicate recovery. A faster opening goes straight to a full block.
Keep short ranges in one read and the existing opening check for sources
that verify torrent pieces.

Why: Holding back every header and byte until the entire 256 KiB arrives
can delay a player after each seek. A smaller prefix lets it parse headers
sooner. Waiting for a full second block can then starve the player,
so grow gradually on slower links. This can cost an extra source call.
Preserve the SFTP queue, lease checks, response bounds and timeouts.
Do not carry observations across requests or schedule a background read.

Date: 2026-12-25
