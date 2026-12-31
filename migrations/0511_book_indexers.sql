-- no-transaction
-- EBookBay and the Internet Archive as indexer kinds of their own. Widening the kind check
-- rebuilds the table the way 0021 did, foreign keys off for the rebuild only; the legacy rename,
-- as triggers name the table while it's away.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;
CREATE TABLE indexers_new (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    -- The endpoint: a Torznab feed (http://192.168.1.10:9696/1/api), or the address of a tracker
    -- Melete reaches itself (https://apibay.org).
    url TEXT NOT NULL,
    -- Sent as the apikey parameter of a Torznab feed; empty where none is needed. A secret:
    -- never in API responses, errors or logs.
    api_key TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    categories TEXT NOT NULL CHECK (json_valid(categories)),
    movie_search_params TEXT NOT NULL CHECK (json_valid(movie_search_params)),
    tv_search_params TEXT NOT NULL CHECK (json_valid(tv_search_params)),
    source TEXT NOT NULL CHECK (source IN ('prowlarr', 'melete')),
    -- The indexer's id in Prowlarr; none for Melete's own.
    source_id INTEGER,
    -- How it's reached.
    kind TEXT NOT NULL DEFAULT 'torznab'
        CHECK (kind IN ('torznab', 'apibay', 'nyaa', 'uindex', 'ebookbay', 'archive')),
    added_at INTEGER NOT NULL,
    -- An admin's own choices, which a Prowlarr import leaves alone (0067, 0149, 0222).
    turned_off INTEGER NOT NULL DEFAULT 0 CHECK (turned_off IN (0, 1)),
    renamed INTEGER NOT NULL DEFAULT 0 CHECK (renamed IN (0, 1)),
    proxy INTEGER NOT NULL DEFAULT 0 CHECK (proxy IN (0, 1)),
    tracker TEXT CHECK (tracker IN ('public', 'private')),
    seed_ratio REAL CHECK (seed_ratio IS NULL OR seed_ratio >= 0),
    seed_hours REAL CHECK (seed_hours IS NULL OR seed_hours >= 0),
    UNIQUE (source, source_id),
    CHECK (source = 'melete' OR source_id IS NOT NULL)
) STRICT;
INSERT INTO indexers_new (id, name, url, api_key, enabled, categories, movie_search_params,
    tv_search_params, source, source_id, kind, added_at, turned_off, renamed, proxy, tracker,
    seed_ratio, seed_hours)
SELECT id, name, url, api_key, enabled, categories, movie_search_params, tv_search_params,
    source, source_id, kind, added_at, turned_off, renamed, proxy, tracker, seed_ratio, seed_hours
FROM indexers;
DROP TABLE indexers;
ALTER TABLE indexers_new RENAME TO indexers;

-- Its triggers went with the old table; made again as they were (0119), under names of their own.
CREATE TRIGGER indexers_sealed_key_insert BEFORE INSERT ON indexers
WHEN NEW.api_key != '' AND substr(NEW.api_key, 1, 10) != 'sealed:v1:'
    AND EXISTS (SELECT 1 FROM secrets_sealed)
BEGIN
    SELECT RAISE(ABORT, 'indexer keys are stored sealed');
END;
CREATE TRIGGER indexers_sealed_key_update BEFORE UPDATE OF api_key ON indexers
WHEN NEW.api_key != '' AND substr(NEW.api_key, 1, 10) != 'sealed:v1:'
    AND EXISTS (SELECT 1 FROM secrets_sealed)
BEGIN
    SELECT RAISE(ABORT, 'indexer keys are stored sealed');
END;

-- Nyaa's English-translated Literature holds light novels beside manga: searched for ebooks too.
UPDATE indexers SET categories = (
    SELECT json_group_array(value) FROM (
        SELECT value FROM json_each(indexers.categories)
        UNION SELECT value FROM json_each('[7020]') ORDER BY value))
WHERE kind = 'nyaa';
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
