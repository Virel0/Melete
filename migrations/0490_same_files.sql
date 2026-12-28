-- The same file kept twice joins what's found in the libraries: one copy is listed, with where
-- the other is and how old it was, so it's known to be there still before anything is moved.
-- The table is made again as SQLite can't change a CHECK, and not by renaming: that reads every
-- trigger again.
CREATE TABLE library_findings_before AS SELECT * FROM library_findings;
DROP TABLE library_findings;
CREATE TABLE library_findings (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    -- Its path in the library.
    rel_path TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN
        ('not_what_it_says', 'runs', 'damaged', 'same_twice', 'leftover', 'empty_folder',
         'unknown')),
    -- Why it's listed, in plain words.
    why TEXT NOT NULL,
    size INTEGER NOT NULL,
    found_at INTEGER NOT NULL,
    -- When an admin said it's fine: it isn't brought up again while it's still that kind.
    dismissed_at INTEGER,
    -- When a noted file was last changed, in Unix seconds; NULL for a folder, and for what was
    -- noted before this was kept.
    modified_at INTEGER,
    -- The other copy of a file kept twice, and when that was last changed.
    other_library_id INTEGER REFERENCES libraries (id) ON DELETE CASCADE,
    other_rel_path TEXT,
    other_modified_at INTEGER,
    UNIQUE (library_id, rel_path),
    CHECK ((kind = 'same_twice') = (other_library_id IS NOT NULL AND other_rel_path IS NOT NULL
        AND other_modified_at IS NOT NULL))
) STRICT;
INSERT INTO library_findings (id, library_id, rel_path, kind, why, size, found_at,
    dismissed_at, modified_at)
SELECT id, library_id, rel_path, kind, why, size, found_at, dismissed_at, modified_at
FROM library_findings_before;
DROP TABLE library_findings_before;

-- The SHA-256 of files read whole to compare them, so an unchanged one isn't read again.
CREATE TABLE file_hashes (
    library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    sha256 BLOB NOT NULL CHECK (length(sha256) = 32),
    PRIMARY KEY (library_id, rel_path)
) STRICT, WITHOUT ROWID;
