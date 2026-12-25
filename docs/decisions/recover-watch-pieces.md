Decision: Let an open watch-only torrent supply a missing or corrupt piece
for another watch-only video in the same login. Only consider active
tickets with different hashes and public v1 manifests. Check the same
file size, piece length, exact file-relative range and digest. Skip any
piece spanning another file, including padding.

Why: An already authorized copy on the same seedbox can fill a playback
gap. A matching title alone cannot establish that the bytes agree.
Check the other manifests in memory first, newest ticket first. Hold
both reader leases during recovery and recheck the login, original
folders, active files, blocklist and import queue. Use pinned SFTP for up
to two matching videos per ticket, with eight seconds total per missing
piece. Keep the other file open for the rest of the response, so a long
gap signs in to the seedbox once, and look both tickets up again for each
piece. Verify both copies against their own piece tables before serving
any bytes. A failed attempt leaves the usual retry behavior in place.

The seedbox can see additional status requests and reads. Recovery never
searches for releases, starts a torrent, changes priorities or writes
files. Each Stream without importing action can still download and seed
an entire release in Deluge. End access to stop that ticket helping
with future gaps. Managed downloads cannot participate.

Date: 2026-12-24
