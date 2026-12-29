Decision: When direct playback loses its connection, keep the browser's last
finite playhead reading if it advanced since the last update. Preserve a
pending seek or restore. Keep the position only in the open player.

Why: A connection can drop between playback updates. Resuming at the earlier
update can repeat a word. A failed reload can also reset the clock, so it
must not overwrite the saved position.

Date: 2026-12-29
