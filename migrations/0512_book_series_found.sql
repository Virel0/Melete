-- Where a work's series comes from: NULL for its own file or folders, which always win; else
-- Open Library or its title beside the author's others, worked out again as books come and go.
ALTER TABLE book_works ADD COLUMN series_from TEXT
    CHECK (series_from IN ('open_library', 'titles'));

-- What Open Library said about a work asked for by this title and author: its series and its
-- number there, or neither. Asked again when the title or author changes, or after a while.
CREATE TABLE book_series_lookups (
    work_id INTEGER PRIMARY KEY REFERENCES book_works (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    series TEXT CHECK (length(series) BETWEEN 1 AND 200),
    number TEXT,
    -- Unix seconds.
    fetched_at INTEGER NOT NULL,
    CHECK (series IS NOT NULL OR number IS NULL)
) STRICT;
