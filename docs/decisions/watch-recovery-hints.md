Decision: Use the optional candidates query on the watch-only list to
suggest other accepted results of a single stored public search. A
suggestion is a local release ID. It never starts or fetches a torrent.

Why: A viewer with missing pieces may have another compatible copy in
the same search. Check only open tickets from this login and require the
same current movie or single episode. Compare listed sizes with the
original manifest, allowing one percent for companion files, between
64 KiB and 32 MiB. Require room for the largest non-padding file. Prefer
the closest size and break ties using the recorded seeder count.

Inspect at most eight rows per ticket and suggest at most three. Skip
known duplicates, managed downloads, blocked releases, stale searches,
unknown hashes and indexers without an enabled public classification.
Bound hint work to half a second. Do not fetch metadata, contact the
download server or extend ticket idle time when displaying hints.

The listing cannot prove the actual metadata is public or compatible.
Starting another stream requires separate confirmation. Existing ticket,
manifest and byte checks still apply before supplying a replacement.

Date: 2026-12-25
