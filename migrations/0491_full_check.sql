-- The fuller check, which an admin starts: every file of the libraries read from start to end.
-- One row: whether it's on (it carries on after a restart), and which time round it is. Reading
-- everything again is the next round.
CREATE TABLE full_check (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    running INTEGER NOT NULL DEFAULT 0 CHECK (running IN (0, 1)),
    round INTEGER NOT NULL DEFAULT 1 CHECK (round >= 1),
    started_at INTEGER,
    finished_at INTEGER
) STRICT;
INSERT INTO full_check (id) VALUES (1);

-- Files read whole, in the version they had, with what's wrong with one that's damaged.
CREATE TABLE file_checks (
    library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    round INTEGER NOT NULL,
    damage TEXT,
    PRIMARY KEY (library_id, rel_path)
) STRICT, WITHOUT ROWID;
