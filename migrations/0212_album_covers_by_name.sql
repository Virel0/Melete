-- Covers looked up by an album's name (MELETE_COVERS_BY_NAME, off by default), for albums in the
-- library with no cover of their own and none from the Cover Art Archive: one row per album
-- asked about, with the artist and title asked for (a renamed album is asked about again, and
-- its cover isn't served meanwhile), the service that gave a cover (NULL when neither had one
-- that matched), the cover's digest (its file in the music covers folder, `named/<album>-
-- <digest>.img`) and when it was asked.
CREATE TABLE album_named_covers (
    album_id INTEGER PRIMARY KEY REFERENCES music_albums (id) ON DELETE CASCADE,
    artist TEXT NOT NULL,
    title TEXT NOT NULL,
    source TEXT CHECK (source IS NULL OR source IN ('deezer', 'itunes')),
    digest TEXT CHECK (digest IS NULL OR (length(digest) = 24 AND digest NOT GLOB '*[^0-9a-f]*')),
    fetched_at INTEGER NOT NULL,
    CHECK ((source IS NULL) = (digest IS NULL))
) STRICT;
