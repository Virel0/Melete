-- no-transaction
-- Searching for every missing book at once, and following a comic series' new volumes.
--
-- "Search all missing" gains a books area (wanted books, audiobooks and comics). Widening the
-- area check means rebuilding the table, as 0450 rebuilt requests: foreign keys off around it,
-- and the legacy rename, so the library sweeps that name runs name the new table once it's
-- renamed. Its one-run-per-area index is made again as it was.
--
-- A wanted comic keeps how many volumes its series had when that was first known
-- (MangaUpdates' count): the volumes after that are the new ones, wanted only when it follows
-- new volumes, and those up to it are the ones "all of it" or "from a volume on" asked for.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;

CREATE TABLE missing_searches_new (
    id INTEGER PRIMARY KEY,
    area TEXT NOT NULL CHECK (area IN ('movies', 'series', 'albums', 'books')),
    -- running; stopping: asked to stop, finishing the search under way; done; stopped;
    -- failed: see message.
    state TEXT NOT NULL CHECK (state IN ('running', 'stopping', 'done', 'stopped', 'failed')),
    -- Searches the run set out to make (a series counts each season), and how many it has
    -- dealt with, made, and grabbed a release from.
    total INTEGER NOT NULL DEFAULT 0 CHECK (total >= 0),
    done INTEGER NOT NULL DEFAULT 0 CHECK (done >= 0),
    searched INTEGER NOT NULL DEFAULT 0 CHECK (searched >= 0),
    grabbed INTEGER NOT NULL DEFAULT 0 CHECK (grabbed >= 0),
    -- What it's searching for now, while running.
    current TEXT,
    -- Why some weren't searched for or grabbed, in plain words: ["Title: why", ...].
    notes TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(notes)),
    message TEXT,
    started_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    -- What a run searches for: what's missing, or upgrades for files below their cutoff.
    goal TEXT NOT NULL DEFAULT 'missing' CHECK (goal IN ('missing', 'cutoff_unmet')),
    -- A run may be for one library's titles alone.
    library_id INTEGER REFERENCES libraries (id) ON DELETE SET NULL
) STRICT;
INSERT INTO missing_searches_new (id, area, state, total, done, searched, grabbed, current,
    notes, message, started_by, started_at, finished_at, goal, library_id)
SELECT id, area, state, total, done, searched, grabbed, current, notes, message, started_by,
    started_at, finished_at, goal, library_id
FROM missing_searches;
DROP TABLE missing_searches;
ALTER TABLE missing_searches_new RENAME TO missing_searches;
-- One run at a time per area.
CREATE UNIQUE INDEX missing_searches_one_per_area ON missing_searches (area)
    WHERE state IN ('running', 'stopping');

-- How many volumes the series had when that was first known; NULL until it is.
ALTER TABLE wanted_comics ADD COLUMN volumes_known INTEGER
    CHECK (volumes_known IS NULL OR volumes_known >= 0);

COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
