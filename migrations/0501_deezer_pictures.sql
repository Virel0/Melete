-- Deezer's covers and artists' pictures for music to request, on only with
-- MELETE_DEEZER_PICTURES: each picture (`cover-` or `artist-` and Deezer's hash of it), who a
-- search listed it for, and when it last did. The picture route serves one only to those it was
-- listed for in the last 30 days, fetching it once; housekeeping forgets older ones, keeps at
-- most 2000 pictures, and deletes the files of any not here. `missed_at` is when Deezer had no
-- such picture, or failed to give it, when they asked: not offered to them again for a day.
CREATE TABLE deezer_pictures (
    picture TEXT NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    listed_at INTEGER NOT NULL,
    missed_at INTEGER,
    PRIMARY KEY (picture, user_id)
) STRICT;
