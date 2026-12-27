-- Files in the libraries that nothing uses, or that aren't what they look like, as the latest
-- whole scan and the reading of new files found them. Only a report: nothing here acts on a file.
CREATE TABLE library_findings (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    -- Its path in the library.
    rel_path TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN
        ('not_what_it_says', 'runs', 'damaged', 'leftover', 'empty_folder', 'unknown')),
    -- Why it's listed, in plain words.
    why TEXT NOT NULL,
    size INTEGER NOT NULL,
    found_at INTEGER NOT NULL,
    -- When an admin said it's fine: it isn't brought up again while it's still that kind.
    dismissed_at INTEGER,
    UNIQUE (library_id, rel_path)
) STRICT;
