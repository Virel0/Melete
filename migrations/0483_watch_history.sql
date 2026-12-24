-- When each person watched what, and for how long: one row for each time they sat down with a
-- file. `playback_progress` keeps only where they are now, so a month or a year can't be worked
-- out from it. A person's own: no route reads it yet, and it goes with their account.
CREATE TABLE watch_history (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The file, and what it was then. No references: a viewing outlives its file.
    file_id INTEGER NOT NULL,
    movie_id INTEGER,
    series_id INTEGER,
    season INTEGER,
    episode INTEGER,
    episode_end INTEGER,
    -- The device's session or key, so two devices at once are two viewings. No reference: it
    -- outlives signing out. NULL when marked by hand.
    token_id INTEGER,
    -- The lasting party it was watched with, if any.
    party_id INTEGER REFERENCES parties (id) ON DELETE SET NULL,
    -- Milliseconds since the epoch, as `music_plays`.
    started_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    -- Time really played, never more than the file's length.
    played_ms INTEGER NOT NULL CHECK (played_ms >= 0),
    -- Where it had got to at `last_at`, in seconds.
    position_seconds REAL NOT NULL CHECK (position_seconds >= 0),
    duration_seconds REAL CHECK (duration_seconds > 0),
    -- Whether it reached the point where the file counts as watched.
    finished INTEGER NOT NULL CHECK (finished IN (0, 1)),
    -- Marked watched by hand: watched, with no time.
    by_hand INTEGER NOT NULL DEFAULT 0 CHECK (by_hand IN (0, 1)),
    -- The language of the audio last heard, when the player said.
    audio_language TEXT
) STRICT;
CREATE INDEX watch_history_recent ON watch_history (user_id, started_at);
CREATE INDEX watch_history_by_file ON watch_history (user_id, file_id);
CREATE INDEX watch_history_party ON watch_history (party_id) WHERE party_id IS NOT NULL;
