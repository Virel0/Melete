-- no-transaction
-- "Search all missing" for wanted songs, and tries given back to those Soulseek never answered.
--
-- Widening the area check means rebuilding the table, as 0457 did for books: foreign keys off
-- around it, and the legacy rename, so the library sweeps that name runs name the new table
-- once it's renamed. Its one-run-per-area index is made again as it was.
--
-- A song's search again counted as one of its three tries even when slskd didn't answer (while
-- it waited for its VPN, say), so songs were given up on without ever being searched for. Tries
-- are counted only once answered from now on; one whose latest try has no answered search on
-- record gets its tries back.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;

CREATE TABLE missing_searches_new (
    id INTEGER PRIMARY KEY,
    area TEXT NOT NULL CHECK (area IN ('movies', 'series', 'albums', 'books', 'songs')),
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
    -- A run may be for one library's titles alone, or for one wanted series alone.
    library_id INTEGER REFERENCES libraries (id) ON DELETE SET NULL,
    wanted_series_id INTEGER REFERENCES wanted_series (id) ON DELETE SET NULL
) STRICT;
INSERT INTO missing_searches_new (id, area, state, total, done, searched, grabbed, current,
    notes, message, started_by, started_at, finished_at, goal, library_id, wanted_series_id)
SELECT id, area, state, total, done, searched, grabbed, current, notes, message, started_by,
    started_at, finished_at, goal, library_id, wanted_series_id
FROM missing_searches;
DROP TABLE missing_searches;
ALTER TABLE missing_searches_new RENAME TO missing_searches;
-- One run at a time per area.
CREATE UNIQUE INDEX missing_searches_one_per_area ON missing_searches (area)
    WHERE state IN ('running', 'stopping');

DELETE FROM soulseek_again
WHERE wanted_song_id IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM searches q
                  WHERE q.wanted_song_id = soulseek_again.wanted_song_id
                    AND q.searched_at >= soulseek_again.last_at
                    AND json_extract(q.soulseek, '$.error') IS NULL);

COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
