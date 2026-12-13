-- What came of making subtitles from a video's speech with the local AI, for videos with none,
-- kept against the file's size and time so each version is read once per model: `made` (kept
-- in the data folder's subtitles/machine/<file id>-<size>-<modified>.vtt, `cues` lines in
-- `language`), `silent` (no one speaks), `beside` (subtitle files lie beside it, so none are
-- made, whatever the model) or `failed` (tried again after a week).
CREATE TABLE machine_subtitles (
    file_id INTEGER PRIMARY KEY REFERENCES media_files (id),
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('made', 'silent', 'beside', 'failed')),
    model TEXT CHECK (model IS NULL OR length(model) > 0),
    language TEXT CHECK (language IS NULL OR length(language) > 0),
    cues INTEGER NOT NULL CHECK (cues >= 0),
    error TEXT,
    made_at INTEGER NOT NULL,
    CHECK ((outcome = 'beside') = (model IS NULL)),
    CHECK ((outcome = 'made') = (language IS NOT NULL AND cues > 0)),
    CHECK ((outcome = 'failed') = (error IS NOT NULL))
) STRICT;
