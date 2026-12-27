Decision: After the opening and ramp of a long completed SFTP preview,
measure pairs of equally sized source reads. Use the pair's throughput
to target about 250 ms per HTTP block in 64 KiB steps up to 256 KiB.
Keep the size when the average is within 200 to 300 ms. A single read
taking a second or longer in this mode resets the next block to 64 KiB.
Keep the existing full-block path when the opening suggests a fixed cost.

Why: A single fast reply can be data already waiting on the client.
Two replies give a less noisy rate. Measuring only the read keeps a
paused HTTP consumer out of that estimate. Reduce long gaps without a
background reader, extra cache, persisted history or new SFTP requests
outside the existing read-ahead queue. Start over on every seek.

Queued SFTP requests start their timers together. Earlier replies can
use most of the ten-second default before a network stall. With up to
1.5 MiB in flight, even 240 KiB/s can take over six seconds to drain.
Allow twenty seconds per SFTP request after a successful first block
and login recheck. The HTTP read deadline stays at twenty-five seconds.
A dead connection may hold a slot longer. Lease checks still surround
each body read so a revoked login cannot collect a delayed block.

Leave the original SSH, metadata and opening timeouts, short ranges
and verified torrent reads alone. A longer outage still ends the body
with an error. Never pad the response or retry an unverified source.

Date: 2026-12-26
