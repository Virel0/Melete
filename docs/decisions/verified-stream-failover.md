Decision: After a missing piece is recovered, allow the next reads and
seeks in the same selection to try that backup first. Both tickets must
be open in this login for different public torrents from the same current
public movie or single-episode search. Require a completed backup, an
unfinished primary and identical size, piece width and full piece table
for single-file videos. A partial match can still repair individual gaps.

Why: Repeatedly reading holes in a stalled video wastes bandwidth. Prefer
a complete copy only after it has supplied good bytes. The server remembers
one ticket identifier per selection in memory. It grants no access and
holds no reader. Each attempt consumes the preference. A verified success
can renew it for 30 seconds. A timeout, cancelled read or failed recheck
returns subsequent reads to their normal order.

Recheck the primary, the backup and the local search before accepting the
result. Never skip the primary digest or the normal checks when opening
a response. Limit each preferred attempt to three seconds and up to four
pieces within the current read. A corrupt batch falls back as a unit.
A copy that took three seconds or longer to repair a gap isn't preferred:
it would miss the limit again and delay every piece it's needed for.
This can add work if the original is already catching up. The seedbox can
observe which open file is read and the playback position. The player gets
no new identifiers. No search, submission, removal or import is triggered.

Date: 2026-12-28
