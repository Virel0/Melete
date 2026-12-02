-- Recaps found by listening, beside intros and credits: a new kind of segment, 'recap'. SQLite
-- can't widen a check, so the segments table is rebuilt with it: its rows are copied aside, and
-- it's made again under its own name. Nothing points at it. Not renamed, as a rename has SQLite
-- check every trigger in the database again. A recap is never told apart as an opening or ending.
CREATE TEMP TABLE media_segments_before AS
SELECT file_id, kind, start_seconds, end_seconds, theme_id FROM media_segments;
DROP TABLE media_segments;
CREATE TABLE media_segments (
    file_id INTEGER NOT NULL REFERENCES media_files (id),
    kind TEXT NOT NULL CHECK (kind IN ('intro', 'credits', 'recap')),
    start_seconds REAL NOT NULL CHECK (start_seconds >= 0),
    end_seconds REAL NOT NULL,
    theme_id INTEGER REFERENCES segment_themes (id),
    PRIMARY KEY (file_id, kind),
    CHECK (end_seconds > start_seconds),
    CHECK (kind != 'recap' OR theme_id IS NULL)
) STRICT;
INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds, theme_id)
SELECT file_id, kind, start_seconds, end_seconds, theme_id FROM media_segments_before;
DROP TABLE media_segments_before;

-- Which version of an episode was looked at for a recap, the way it was done then, and the
-- end of the intro it was looked for around (NULL when it had none): a file whose intro has
-- changed since is looked at again. A recap found is a 'recap' segment.
CREATE TABLE media_recap_scans (
    file_id INTEGER PRIMARY KEY REFERENCES media_files (id),
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    scanned_at INTEGER NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1),
    intro_end REAL,
    -- Why its audio couldn't be read; NULL when it was.
    error TEXT
) STRICT;

-- Each user's own way with recaps: nothing shown ('off'), a Skip recap button ('manual', the
-- default), or skipped by itself ('automatic'). Until now everyone was offered Skip recap, and
-- the setting to skip parts by themselves covered recaps too, so everyone keeps what they had:
-- whoever had it on keeps recaps skipped, everyone else keeps the button.
ALTER TABLE user_playback ADD COLUMN recaps TEXT NOT NULL DEFAULT 'manual'
    CHECK (recaps IN ('off', 'manual', 'automatic'));
UPDATE user_playback SET recaps = 'automatic' WHERE auto_skip = 1;
