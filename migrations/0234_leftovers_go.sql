-- Torrents with Melete's label that it no longer follows are now removed from Deluge with
-- their data once seeded. Each leftover keeps when Melete first found it, by its own clock, so
-- one is never removed within an hour of being found, whatever the download server's clock says.
ALTER TABLE download_leftovers ADD COLUMN listed_at INTEGER;

-- The indexer a torrent Melete added came from, kept when its download is taken off the list,
-- so a torrent left in Deluge seeds as its indexer asks before Melete removes it. Kept a year.
CREATE TABLE forgotten_torrents (
    infohash TEXT PRIMARY KEY,
    indexer_id INTEGER REFERENCES indexers (id) ON DELETE SET NULL,
    forgotten_at INTEGER NOT NULL
) STRICT;
CREATE TRIGGER downloads_forgotten AFTER DELETE ON downloads
WHEN OLD.source = 'torrent' AND OLD.added_here = 1 AND OLD.infohash IS NOT NULL
    AND OLD.indexer_id IS NOT NULL
BEGIN
    INSERT INTO forgotten_torrents (infohash, indexer_id, forgotten_at)
    VALUES (lower(OLD.infohash), OLD.indexer_id, CAST(strftime('%s', 'now') AS INTEGER))
    ON CONFLICT (infohash) DO UPDATE
        SET indexer_id = excluded.indexer_id, forgotten_at = excluded.forgotten_at;
    DELETE FROM forgotten_torrents
    WHERE forgotten_at < CAST(strftime('%s', 'now') AS INTEGER) - 365 * 86400;
END;
