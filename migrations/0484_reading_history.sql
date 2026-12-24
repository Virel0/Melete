-- When each person read or listened to what, and for how long: one row for each time they sat
-- down with a book, comic or audiobook on a device. `book_progress` keeps only where they are
-- now. A person's own: no route reads it yet, and it goes with their account.
CREATE TABLE reading_history (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The edition, and the work it held then. No references: a reading outlives its file.
    edition_id INTEGER NOT NULL,
    work_id INTEGER NOT NULL,
    -- As the device names itself; '' when it doesn't.
    device TEXT NOT NULL,
    -- Milliseconds since the epoch, by the device's own clock when it said.
    started_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    -- Time really spent.
    read_ms INTEGER NOT NULL CHECK (read_ms >= 0),
    -- How far through the whole edition it began, had got to at `last_at`, and got at most
    -- (0 to 1).
    from_progression REAL NOT NULL CHECK (from_progression BETWEEN 0 AND 1),
    progression REAL NOT NULL CHECK (progression BETWEEN 0 AND 1),
    furthest REAL NOT NULL CHECK (furthest BETWEEN 0 AND 1)
) STRICT;
CREATE INDEX reading_history_recent ON reading_history (user_id, started_at);
CREATE INDEX reading_history_by_edition ON reading_history (user_id, edition_id, device);
