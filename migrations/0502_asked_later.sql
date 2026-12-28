-- Artists and albums found on Deezer and asked for while MusicBrainz, which says which they are,
-- didn't answer: looked up again in the background, then asked for as their asker would have.
-- `request` is what was sent, as JSON. `why` is set once it's given up, saying why, and
-- `next_at` is when it's looked up next. One asked for (or taken back) goes. Ids are never used
-- again: a lookup under way knows its row by it.
CREATE TABLE asked_later (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('artist', 'album')),
    deezer_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    artist TEXT,
    request TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    tries INTEGER NOT NULL DEFAULT 1,
    next_at INTEGER NOT NULL,
    why TEXT,
    UNIQUE (user_id, kind, deezer_id)
) STRICT;
