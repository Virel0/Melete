Decision: Offer MELETE_DELUGE_EDGE_START=1 for new public watch-only
torrents with one large file. Keep sequential mode on by default. When
enabled, ask Deluge to prioritize first and last pieces without sequential
mode, then request sequential mode once both ends are available or on the
last valid poll. Keep the existing first/last preference. Do not combine
this with MELETE_DELUGE_PLAYHEAD=1.

Why: Some browsers request the end even with an MP4 index at the front.
Sequential mode can leave the end unavailable until completion. Waiting
for both ends can delay the beginning or leave gaps farther into a film.

Require one configured daemon, a public manifest with at most 32,768
pieces and 16 nonempty files, one file of at least 8 MiB and at most
1 MiB of extras. Inspect the first and last MiB of the large file in
Deluge's map. The map only schedules the switch. Playback still verifies
all requested pieces. Never send the viewing position or file path.

Check immediately and at most nine more times at five-second intervals,
within one minute. Require the same daemon, hash, random folder, file
table and addition time. A changed label, move, priority, inactive file,
closed ticket or revoked login prevents the switch. Only request the
sequential option once. Never retry the write, reconnect, or change
global settings. Deluge cannot make the check and write atomic. Operators
should leave this off when other software replaces torrents or changes
their order. If Melete stops or a check fails, the torrent can remain in
normal nonsequential mode.

Date: 2026-12-29
