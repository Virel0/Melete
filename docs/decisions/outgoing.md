Decision: Every request of Melete's HTTP clients, and every connection it makes for what isn't
HTTP, is noted in memory for admins to see: the last 2,000 of the last day, and counts by the hour
for a week. Nothing of it is written to disk, logged or sent. A part of a request is kept only when
it's known to hold no secret (a parameter by its name, the path of a public API, the body of a
service whose key goes in a header); everything else is left out before it's noted. So is what's
asked of an AI or of ListenBrainz, and nothing says who a request was for: what someone watched or
listened to is theirs alone. Words searched for are shown, as they leave the house.

Why: "Nothing leaves without your say" is worth more when anyone can look. A list of what looks
like a secret would miss the next one, so the list is of what's harmless instead. In memory, it
can't end up in a backup, and a restart clears it.

Date: 2026-12-31
