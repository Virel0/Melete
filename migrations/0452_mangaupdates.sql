-- Manga series found on MangaUpdates, for requests.
--
-- A search's series are kept, so a request can name one by its id and take its title from what
-- MangaUpdates said. A series asked for has its page read once a week at most: its volume
-- count, whether it's complete, and a coloured edition listed as a series of its own. Series
-- nothing names are forgotten 30 days after a search last listed them.
CREATE TABLE mangaupdates_series (
    id INTEGER PRIMARY KEY CHECK (id > 0),
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    -- Manga, Manhwa, Manhua, Novel and so on.
    kind TEXT,
    year INTEGER,
    -- From its page, once read.
    volumes INTEGER CHECK (volumes IS NULL OR volumes >= 0),
    complete INTEGER CHECK (complete IS NULL OR complete IN (0, 1)),
    coloured_id INTEGER CHECK (coloured_id IS NULL OR coloured_id > 0),
    coloured_title TEXT CHECK (coloured_title IS NULL OR length(coloured_title) BETWEEN 1 AND 300),
    -- Unix seconds its page was last read; NULL when it never was.
    details_at INTEGER,
    -- Unix seconds a search last listed it.
    seen_at INTEGER NOT NULL,
    CHECK ((coloured_id IS NULL) = (coloured_title IS NULL))
) STRICT;

-- The series a comic request names, when it was found on MangaUpdates.
ALTER TABLE requests ADD COLUMN mu_series_id INTEGER
    CHECK (mu_series_id IS NULL OR (kind = 'comic' AND mu_series_id > 0));
ALTER TABLE wanted_comics ADD COLUMN mu_series_id INTEGER
    CHECK (mu_series_id IS NULL OR mu_series_id > 0);
