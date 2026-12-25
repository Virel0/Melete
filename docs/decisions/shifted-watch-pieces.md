Decision: Prefer matching whole pieces. If a supporting torrent stores
the same-sized video at a different alignment, try a complete interior
piece only when two full supporting pieces fit inside that video.
Limit these reads to two pieces of up to 4 MiB each. Verify both
supporting pieces, then check the reconstructed bytes against the
original torrent before serving anything.

Why: A subtitle or text file before the video can shift every piece.
A matching length alone is weak evidence. Limit shifted recovery to
different releases explicitly started in this login from the same
movie or single-episode search. Require public v1 metadata and enabled
indexers explicitly classified as public when the streams start and
during recovery. Recheck the original search time, selected title,
indexer, current acceptance and any listed hash in the local database.
Keep no link or indexer credential on the ticket.

The seedbox sees the additional reads. No new torrents, indexer requests
or persistent copies are needed. Reject edges that need another file,
a shortened supporting piece or padding. A different cut, stale search
or bad piece leaves the normal retry path available.

Date: 2026-12-24
