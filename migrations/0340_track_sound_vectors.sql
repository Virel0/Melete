-- Each music track's vector from the local AI's sound encoder, for finding music by how it
-- sounds: made in the background from a few ten-second stretches of the file, kept against the
-- file's size and time and the model that made it, so a changed file or a new model makes it
-- again. A track that couldn't be read keeps why in `error`, with no vector, and is tried
-- again after a week.
CREATE TABLE music_track_sound_vectors (
    track_id INTEGER PRIMARY KEY REFERENCES music_tracks (id) ON DELETE CASCADE,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    model TEXT NOT NULL CHECK (length(model) > 0),
    -- Little-endian 32-bit floats, of unit length.
    vector BLOB CHECK (vector IS NULL OR (length(vector) > 0 AND length(vector) % 4 = 0)),
    error TEXT,
    made_at INTEGER NOT NULL,
    CHECK ((vector IS NULL) = (error IS NOT NULL))
) STRICT;
