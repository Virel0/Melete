-- Torrents in Deluge that Melete doesn't follow, at the latest check: ones carrying Melete's
-- label that it no longer follows, and others in error. Listed for an admin, never removed;
-- the whole list is replaced at each check.
CREATE TABLE download_leftovers (
    infohash TEXT PRIMARY KEY
        CHECK (length(infohash) = 40 AND infohash NOT GLOB '*[^0-9a-f]*'),
    kind TEXT NOT NULL CHECK (kind IN ('labelled', 'errored'))
);
