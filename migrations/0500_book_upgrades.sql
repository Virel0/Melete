-- Whether books are upgraded: a wanted book Melete downloaded is looked for in a better format,
-- and a manga volume it took in black and white in colour. One row; off until an admin turns it
-- on.
CREATE TABLE book_upgrades (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    updated_at INTEGER NOT NULL
) STRICT;
