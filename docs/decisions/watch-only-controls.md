Decision: Offer Stream without importing after an explicit confirmation
on accepted video torrent results. Show sessions for this login together
in the video queues. Open the existing player paused by default. Closing
the player leaves access available until it expires or the viewer ends it.

Why: Submitting a torrent can use remote storage and start seeding.
Losing a reply should send the viewer to the Queue and Deluge to check,
without an automatic retry. These sessions have no managed download or
library category. A Queue refresh must never start playback, and the
normal downloads poll must never dismiss a watch-only preview. The
browser keeps ticket ids in memory and links to the Queue without one.

Date: 2026-12-23
