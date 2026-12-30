Decision: During direct watch-only playback, allow a short run of late
pieces once the response has delivered data. Try verification, authorized
backups and any enabled deadline hint as usual. On a gap, wait one second
and recheck the login and ticket locally. Confirm the same torrent, folder
and active file with Deluge, recheck access and verify the whole piece
again on the same SFTP handle.

When a following whole piece could qualify, include Deluge's piece map
in the status lookup for this torrent. Only public manifests with at most
32,768 pieces qualify for this advice. If a valid map reports the next
piece pending, the current repair succeeds and the next read actually
fails, allow another wait of 700 ms with the same checks. Allow up to
two immediately following pieces. Keep one three-second window for all
waits, checks and rereads, within each block's original deadline.

Why: A download catching up in order can supply several pieces just after
each read. Continuing the same HTTP range avoids discarding buffered data
and opening another connection. A wait can still cost time if Deluge is
behind. Retry each piece at most once. Only retry whole public pieces in
the selected file. Limit total reread bytes to the contiguous delivery
before the first gap, with a 1 MiB floor and 8 MiB cap. A short seek
cannot authorize an expensive second read.

Missing or malformed maps leave the single retry available. The status
request sends no piece number or viewing position. No plugin is needed.
Dropping the response cancels the wait. Keep the existing behavior for
a missing first block, private torrents, paused transfers, conversion
and browser retries after an unresolved gap.

Date: 2026-12-29
