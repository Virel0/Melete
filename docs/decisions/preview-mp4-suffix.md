Decision: Extend the optional MELETE_DELUGE_PLAYHEAD=1 deadline requests
to direct playback from byte zero of an active public watch-only MP4 or
M4V. Once the requested opening block verifies, inspect up to 16 box
headers already in memory. If a leading ftyp and optional padding lead
to an mdat ending beyond the block in the second half of the file
with 8 bytes to 16 MiB left, ask for a window at the next box.
If that box starts in a shared last piece, anchor the window on the preceding whole piece of the selected file.
Skip the request without a whole anchor. Front-loaded indexes, unknown
layouts and malformed lengths get no prediction.

Why: An MP4 player may need the moov box at the end before it can play
the beginning. A sequential download can leave it waiting for almost
the entire file. This prediction discloses startup and a likely index
position to the configured Deluge daemon. It uses the same login, file,
folder and ticket checks and the same one-second budget as a stall hint.
Skip predictions for eight seconds after any attempt on the ticket.
The optional plugin skips pieces already held and limits its deadline
window to eight pieces or 16 MiB for eight seconds. The box may be
something else and the pieces may still be unavailable. There are no
extra file reads. Every later seek must verify its own bytes as usual.

Date: 2026-12-29
