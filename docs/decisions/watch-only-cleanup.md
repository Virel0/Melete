Decision: Keep watch-only downloads by default. An uncapped admin can
add `?cleanup=true` to the submission to allow Deluge to remove this
whole torrent and its data. Check the response's `cleanup` flag. When
evidence is missing after submission, playback can still work with the
flag off. This consent is independent of removal settings for imports.

Why: A viewer may want the seedbox space back. Closing the ticket stops
playback at once. Closing or 30 minutes without a selection or playback
allows checks once readers have left. A pending closed ticket is hidden
but counts toward the four slots. Checks run about once a minute and
stop at six hours from submission. They require the original full admin
login. Restarting or replacing the router discards the tickets. Never
adopt an existing torrent or reconstruct permission from a folder name.

Require a new random destination absent on pinned SFTP, one configured
Deluge daemon, the same hash, addition time and destination, no moves
or label and an exact ordered v1 manifest of up to 256 ordinary files.
Reject skipped, empty or padding files. Check only the declared folders
under this temporary destination for extra entries, links and changed
sizes. SFTP never writes. Ask for only the save paths of other torrents.
Check for overlap when granting permission and again before removal.
An existing overlap starts the stream with cleanup off. Closing that
stream releases its slot immediately. A shared path, ancestor or
descendant blocks cleanup. This includes an
ordinary torrent saving directly to the parent. Use a dedicated mapped
folder if needed. An existing Melete download also blocks cleanup.

Require active seeding, every file complete, and any Deluge stop ratio
met. Respect the current indexer ratio or hours, whichever comes first.
A public indexer has no wait, but a private torrent from one is retained.
An unset indexer follows general settings, with at least a ratio of one
or two weeks for private metadata, an unknown tracker treated as private
or no indexer at submission. A later missing indexer blocks cleanup.
Long waits may outlast the ticket. Check Deluge for anything left behind.

Deluge removes by hash. Recheck ownership on the same session just
before the one removal attempt and never replay an uncertain reply.
This cannot exclude a concurrent external change between checks and
removal or distinguish an identical replacement with the same reported
addition time. Use only with a trusted daemon and a destination under
exclusive control. Leave cleanup off if other writers can change it.

Date: 2026-12-23
