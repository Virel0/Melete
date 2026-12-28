Decision: When MusicBrainz doesn't answer within 15 seconds about an artist or
album found on Deezer and asked for, `POST /api/v1/requests` answers 202 and
keeps it, 100 a user at most. It's looked up after half a minute, then 2, 5 and
15 minutes, then hourly, and becomes a request with what its asker may do by
then. One that can't be told for sure, or isn't answered about in three days,
stays listed with the reason. It isn't a request until it's found.

Why: MusicBrainz is often busy for minutes at a time, and people were told to
try again themselves. A request needs MusicBrainz's id, which tells two of the
same thing apart, so what has none yet is kept in a table of its own instead of
loosening that.

Date: 2026-12-28
