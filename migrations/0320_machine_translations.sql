-- Subtitles translated with the local AI when someone asks, one per version of a file (its
-- size and time) and language: `waiting` (the subtitle to translate kept beside where the
-- translation goes, for the background task), `made` (kept in the data folder's
-- subtitles/machine/<file id>-<size>-<modified>.<language>.vtt, `cues` lines) or `failed`
-- (`error` says why; asked for again, it's tried again). `source_track` is the subtitle's id in
-- the file's subtitle list and `source_language` its language; `model` the pair translating it.
CREATE TABLE machine_translations (
    file_id INTEGER NOT NULL REFERENCES media_files (id),
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    language TEXT NOT NULL CHECK (length(language) BETWEEN 2 AND 3),
    source_track TEXT NOT NULL CHECK (length(source_track) > 0),
    source_language TEXT NOT NULL CHECK (length(source_language) BETWEEN 2 AND 3),
    model TEXT NOT NULL CHECK (length(model) > 0),
    state TEXT NOT NULL CHECK (state IN ('waiting', 'made', 'failed')),
    cues INTEGER NOT NULL CHECK (cues >= 0),
    error TEXT,
    asked_at INTEGER NOT NULL,
    made_at INTEGER,
    PRIMARY KEY (file_id, size, modified_at, language),
    CHECK (language <> source_language),
    CHECK ((state = 'failed') = (error IS NOT NULL)),
    CHECK ((state = 'made') = (cues > 0)),
    CHECK ((state = 'waiting') = (made_at IS NULL))
) STRICT;
