Decision: An operator with a Pieria helper supporting transcode-source
--batch-reads can set MELETE_PIERIA_PREVIEW_BATCH=1 and restart. Use it
only when converting an already complete download with copied AAC. The
default and every other value keep the existing request size. Unset the
setting before switching back to an older helper.

Recheck the original download and its selected file as usual. Keep
active selections on the piece verifier even if the transfer finishes.
Temporary streams and direct playback keep their original reads.
Never accept this choice from the player.

For cut requests on a completed file over 256 KiB, set up the
SFTP queue with twelve 128 KiB reads in place of twenty-four 64 KiB reads.
This keeps 1.5 MiB in flight. It happens before the probe can establish
whether the video has audio. The helper still uses its usual request sizes
for the probe and video-only conversions. Playlist requests keep the
smaller SFTP prefix.

Why: With interleaved audio, the two readers can ask for many consecutive
64 KiB pages. Grouping them into requests of at most 256 KiB reduces
round trips on a slow link. A seek can then fetch some extra data.
Do not wait on a future torrent piece for that benefit. Retain the
12 MiB helper window, the per-read login checks and the shared time and
byte limits across the optional VA-API attempt and CPU fallback.

Date: 2026-12-27
