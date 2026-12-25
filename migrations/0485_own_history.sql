-- Whether each person's viewing and reading history is kept: their own choice, on unless they
-- turn it off. Someone who has never chosen has no row.
CREATE TABLE own_history (
    user_id INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    keeping INTEGER NOT NULL CHECK (keeping IN (0, 1)),
    -- Milliseconds since the epoch: when they last turned it on or off. What they watched or
    -- read before it was turned on again is never recorded.
    changed_at INTEGER NOT NULL
) STRICT;
