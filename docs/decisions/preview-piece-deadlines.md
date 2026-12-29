Decision: Set MELETE_DELUGE_PLAYHEAD=1 and restart to allow one short
deadline request after direct playback stalls on a public watch-only
torrent. Unset it and restart to turn the feature off. Download previews
must already be enabled. This needs the optional MeletePlayhead daemon
plugin installed and enabled by an authorized operator on Deluge 2.
The Deluge Web session must have admin access. Do not enable this when
another scheduler manages the same deadlines.

Why: Sequential downloads can take a long time to reach a distant seek.
Only a whole piece inside the selected file can trigger a request, after
normal verification and recovery have failed. For the additional MP4
startup case see preview-mp4-suffix.md. No hints for managed
imports, private manifests, completed files, paused streams, conversion,
or HEAD requests. Recheck the same admin login, ticket, download, folder
and file before sending a hint. A failed read still fails. The next
request must verify any newly available bytes as usual.

The existing authenticated Deluge connection receives the torrent hash,
SHA-256 of the reserved folder, file index, torrent-relative piece
number and random ticket-specific owner. The daemon can infer playback
position. No filename, URL or browser identifier is sent to the plugin.
The client keeps only the random owner and last attempt time in memory
on the ticket. The hint and checks together have one second. Leave
at least two seconds between attempts on the same ticket.

The daemon limits the window to eight pieces or 16 MiB and expires it
after eight seconds without renewal. Closing a stream stops new hints.
An existing window can last until expiry. A missing or unresponsive
plugin does not trigger installation, a reconnect to discover its methods
or a change to file priorities. Hints cannot make unavailable peers appear.

Date: 2026-12-28
