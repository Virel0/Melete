-- Styled (ASS/SSA) subtitles fetched for an anime episode that has none, when an admin asks:
-- from the feed address set in Settings (MELETE_STYLED_SUBTITLES_FEED), kept only once their
-- timing fits the episode's video, and never written into the library. One per file, kept
-- against the version of the file they were fitted to (its size and time): the script in the
-- data folder's subtitles/styled/<file id>-<size>-<modified>/subtitles.ass, its fonts beside
-- it as font<n>. `source` is the feed's host and `release` the release they came from;
-- `fitted_by` says what the timing was checked against (the file's own plain subtitles, or the
-- speech the local AI heard), `shifts` how it was moved ([[from, seconds], …], from in the
-- fetched script's own time), `matched` how many of `lines` dialogue lines fit, and `fonts`
-- the fonts kept ([{"file_name", "mime_type", "size"}, …], font<n> by place).
CREATE TABLE styled_subtitles (
    file_id INTEGER PRIMARY KEY REFERENCES media_files (id),
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    language TEXT NOT NULL CHECK (length(language) BETWEEN 2 AND 8),
    source TEXT NOT NULL CHECK (length(source) > 0),
    release TEXT NOT NULL CHECK (length(release) > 0),
    fitted_by TEXT NOT NULL CHECK (fitted_by IN ('subtitles', 'speech')),
    shifts TEXT NOT NULL CHECK (json_valid(shifts) AND json_type(shifts) = 'array'),
    lines INTEGER NOT NULL CHECK (lines > 0),
    matched INTEGER NOT NULL CHECK (matched BETWEEN 0 AND lines),
    fonts TEXT NOT NULL CHECK (json_valid(fonts) AND json_type(fonts) = 'array'),
    fetched_at INTEGER NOT NULL
) STRICT;

-- The last time an admin asked for an episode's styled subtitles, and what came of it:
-- `waiting` (in line, or being looked for), `kept`, `refused` (nothing found that fits, and
-- `reason` says why) or `failed` (the feed or a file couldn't be read; `reason` says which).
CREATE TABLE styled_subtitle_asks (
    file_id INTEGER PRIMARY KEY REFERENCES media_files (id),
    state TEXT NOT NULL CHECK (state IN ('waiting', 'kept', 'refused', 'failed')),
    reason TEXT,
    asked_at INTEGER NOT NULL,
    done_at INTEGER,
    CHECK ((state = 'waiting') = (done_at IS NULL)),
    CHECK ((state IN ('refused', 'failed')) = (reason IS NOT NULL))
) STRICT;
