-- The admins' rules for book, audiobook and comic releases: the formats each kind takes, best
-- first, and whether a manga wanted in colour may be taken in black and white when no coloured
-- release is found. One row, as JSON; until an admin saves them, the defaults hold.
CREATE TABLE book_release_rules (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    rules TEXT NOT NULL CHECK (json_valid(rules) AND json_type(rules) = 'object'),
    updated_at INTEGER NOT NULL
) STRICT;
