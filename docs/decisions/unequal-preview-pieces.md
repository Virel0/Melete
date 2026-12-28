Decision: Let the existing shifted-piece recovery path handle unequal
piece sizes. Require both releases to be active in this login from the
same accepted public search. Require the same file size. Limit each
piece size to 4 MiB and work for one missing piece to at most four
supporting pieces and 8 MiB. Every supporting piece must fit entirely
inside the selected video. A partial last piece is valid only when the
torrent ends there. Equal-width shifted recovery keeps its existing rules.

Why: Identical videos can be split differently. Deluge's progress and
file sizes do not establish that the content matches. Read through the
supporting stream's own verification first, then check the assembled bytes
against the original piece digest, even for a one-byte seek. If either
check fails, the normal retry path remains. A different piece layout
never authorizes switching the whole video. The seedbox sees extra reads.
No torrents are started, imported or removed by this operation.

Date: 2026-12-28
