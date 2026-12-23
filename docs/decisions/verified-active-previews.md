Decision: Extend the opt-in download preview API to a recently grabbed
single-file v1 torrent. Keep the same uncapped admin, session, mapped
SFTP and read-only restrictions. Only a new successful movie or series
grab with a matching info hash can supply a piece table.

Why: A growing file may have holes even where Deluge reports progress.
Check each entire piece before releasing any bytes from it. A missing
piece can interrupt a stream. Opening a new range rechecks the torrent
and the data. An active selection continues to require verification
even if the transfer finishes between seeks.

Keep up to four tables for up to six hours in the download client.
Each table has at most 200,000 piece hashes. Keep the file name as a
digest and discard the metainfo, including tracker addresses. Each
open response can hold its table and one verified piece up to 16 MiB.
On eviction, expiry or restart, a fresh request for the active selection
fails closed. Completed downloads still have the existing preview path.

This first step excludes magnets, file sets and v2 torrents. It sends
no peer requests and changes no priorities, seeding or import settings.

Date: 2026-12-23
