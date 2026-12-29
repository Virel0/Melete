Decision: During a direct web preview of an active MP4, after a startup
failure or stall before metadata, inspect up to 256 opening bytes using
the existing authenticated URL. For a conventional MP4 with a large mdat
after ftyp and optional padding, try the eight bytes of the next box
when the suffix is at most 16 MiB. A pending piece response (503 with
the route's two-second retry hint) allows up to six checks in all. Retry
only that range while waiting. Keep the original three-check startup
limit otherwise. Stop retries, closing the player and revocation still
take precedence.

Why: Some browsers report an unsupported video when the beginning is
available but the index near the end is missing. Repeated reloads can
discard the same data. A hosted Deluge may have no scheduling plugin.
A range check can wait for the download without changing its priorities
or contacting peers. The predicted box need not be the index and a
readable header does not guarantee complete metadata. Let the browser
load the video normally after a successful check. Prefix and tail share
one fifteen-second timeout. Keep the prediction only in this retry, with
no position report or persistent storage.

Date: 2026-12-29
