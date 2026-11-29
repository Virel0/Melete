-- Watch parties that last: a party has a name, the household member who made it, and its own
-- history, kept between the times it's open. (Each time it's open is a session: a row of
-- `watch_parties`, which keeps what plays, who's in and the guests' links, and ends as today.)
-- Only who made a party renames, reopens or deletes it; deleting it removes its history, never
-- anyone's own (`playback_progress`).
CREATE TABLE parties (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    owner_user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Unix milliseconds, as `watch_parties`.
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

-- The household members a party is listed for: who made it, and whoever has been in it since.
CREATE TABLE party_people (
    party_id INTEGER NOT NULL REFERENCES parties (id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (party_id, user_id)
) STRICT;
CREATE INDEX party_people_user ON party_people (user_id);

-- Where a party got to in each file it has watched together, kept as `playback_progress` keeps
-- one member's (positions in seconds, `updated_at` in Unix seconds), so the party has its own
-- "next up". Watching alone never writes here.
CREATE TABLE party_progress (
    party_id INTEGER NOT NULL REFERENCES parties (id) ON DELETE CASCADE,
    file_id INTEGER NOT NULL REFERENCES media_files (id) ON DELETE CASCADE,
    position_seconds REAL NOT NULL CHECK (position_seconds >= 0),
    duration_seconds REAL CHECK (duration_seconds > 0),
    watched INTEGER NOT NULL DEFAULT 0 CHECK (watched IN (0, 1)),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (party_id, file_id)
) STRICT;
CREATE INDEX party_progress_recent ON party_progress (party_id, updated_at);
