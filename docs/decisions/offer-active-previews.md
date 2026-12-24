Decision: Offer Stream without importing for a download in progress
only on an uncapped admin connection when the configured download
client has a matching piece table. Open paused by default for these
downloads. The viewer can uncheck that option before choosing a file.

Why: The Downloads page refreshes regularly. An invitation to check
should require only local information. Deluge is consulted after a
click and SFTP only when the player requests media. A viewer can
check the buffer before playing a file that still has missing pieces.
A refresh can close an ineligible preview but never starts playback.

Date: 2026-12-23
