Decision: Use the pinned SFTP session of the current HTTP response for
reads from another watch-only ticket on the same seedbox. Require fresh
ticket, folder, file and digest checks for each missing piece.

Why: Repeating the SSH handshake on every hole delays playback. A second
handle on the existing connection can read a different file without
changing the primary file cursor. Closing the response releases the
connection and closing a supporting stream prevents fresh recovery.
Keep handles, permissions and data out of any cross-request cache.

Date: 2026-12-24
