Decision: Start each watch-only or preview range with the existing 256 KiB
limit. After a read takes at least 500 ms, try a 128 KiB block. If the
trial saves no more than a quarter of the wait, return to full size until
a read takes under 250 ms. Otherwise use smaller blocks until two in a row
arrive within 150 ms each.

Why: Waiting for a full block can delay playback as bandwidth drops. On
a link with high fixed latency, or when verifying whole torrent pieces,
smaller requests may instead cost extra round trips. A single fast hit on
a cached piece is weak evidence of recovery.

Time only the read, excluding pauses between requests for body data.
Keep timing state inside one response. Keep the first block check, one
read per body poll, lease checks, piece verification, timeout and SFTP
queue limits unchanged. Never schedule speculative reads in the HTTP
handler or persist connection measurements.

Date: 2026-12-25
