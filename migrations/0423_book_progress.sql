-- Each person's place in each book or comic, as the reader app keeps it: a Readium Locator
-- (the chapter or page as the manifest names it, the progression through it and through the
-- whole edition, the chapter's title and a few words of text), the device that wrote it, and
-- when, in Unix milliseconds. One place per person and edition; the newest wins.
CREATE TABLE book_progress (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    href TEXT NOT NULL CHECK (length(href) BETWEEN 1 AND 200),
    progression REAL NOT NULL CHECK (progression BETWEEN 0 AND 1),
    total_progression REAL NOT NULL CHECK (total_progression BETWEEN 0 AND 1),
    title TEXT CHECK (length(title) <= 500),
    text TEXT CHECK (length(text) <= 1000),
    device TEXT CHECK (length(device) <= 100),
    updated_at INTEGER NOT NULL CHECK (updated_at >= 0),
    PRIMARY KEY (user_id, edition_id)
) STRICT;
CREATE INDEX book_progress_by_edition ON book_progress (edition_id);
