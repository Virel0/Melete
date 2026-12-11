-- How torrents from each indexer are seeded once what they brought is in the library: NULL (as
-- before: the general setting for imported torrents decides), 'public' (removed from Deluge at
-- once) or 'private' (seeded to seed_ratio or seed_hours, whichever comes first, then
-- removed). A Prowlarr import leaves it as an admin set it.
ALTER TABLE indexers ADD COLUMN tracker TEXT CHECK (tracker IN ('public', 'private'));
ALTER TABLE indexers ADD COLUMN seed_ratio REAL CHECK (seed_ratio IS NULL OR seed_ratio >= 0);
ALTER TABLE indexers ADD COLUMN seed_hours REAL CHECK (seed_hours IS NULL OR seed_hours >= 0);

-- The indexer a torrent was grabbed from, for its seeding. NULL for one whose indexer isn't
-- known or was removed: it follows the general setting, as every download did before.
ALTER TABLE downloads ADD COLUMN indexer_id INTEGER REFERENCES indexers (id) ON DELETE SET NULL;

-- Torrents grabbed before: the indexer of the search results with the same title, when exactly
-- one indexer had it.
UPDATE downloads SET indexer_id = (
    SELECT min(d.indexer_id) FROM release_decisions d
    WHERE d.title = downloads.title AND d.indexer_id IS NOT NULL
    HAVING count(DISTINCT d.indexer_id) = 1)
WHERE source = 'torrent' AND indexer_id IS NULL;
