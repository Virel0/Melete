Decision: During a direct watch-only download, allow one more read of a missing
piece after a response has already delivered data. First try verification,
authorized backups and any enabled deadline hint as usual. On a gap, wait one
second and recheck the login and ticket locally. Confirm the same torrent,
folder and active file with Deluge, recheck access and verify the whole piece
again on the same SFTP handle. Allow three seconds in all for the wait, checks
and read, within the original block deadline.

Why: A piece may land just after the first read. Finishing the same HTTP range
avoids discarding the response and opening another connection. Limit this to
one attempt per response and a public piece of at most 1 MiB wholly inside
the file. Dropping the response cancels the wait. Keep the existing behavior
for a missing first block, other read errors, paused torrents and conversion.

The extra Deluge status check uses the same torrent hash and file fields as
playback. It sends no viewing position or piece number. No plugin is needed.
A second gap or another failed check ends the response as before.

Date: 2026-12-29
