Decision: Allow a recent v1 torrent with several files to supply
verified download previews. Match the entire Deluge file list by
index, path digest and size on every request. Keep only the manifest
digests, lengths, offsets and padding flags in the recent tables.

Why: In a file set, a torrent piece can begin before the chosen video
or end after it. Even a tiny seek at an edge must verify the entire
piece. Read the required spans of adjacent selected files on the same
pinned SFTP connection, with the same folder and link checks. Stop
after 16 neighboring opens per piece. Only explicit padding contributes
zeros. A skipped neighbor can block an edge without blocking a seek
into an independent interior piece.

Keep only the chosen file's verified bytes in the one-piece cache.
The player receives file-relative lengths, ranges and bytes. Deluge
paths stay on the server. The preview changes no priorities, imports
or seeding settings. Magnets and v2 releases still require completion.

Date: 2026-12-23
