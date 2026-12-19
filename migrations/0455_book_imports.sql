-- Bringing downloaded ebooks and audiobooks home.
--
-- Before a book's files are put in place they're checked against the wanted book: what the
-- file says its title, author, ISBN and language are. One that doesn't fit, or says nothing
-- about itself, is held: nothing is placed, it stays on the download server, and `held` says
-- why until an admin chooses. "Import anyway" brings it home unchecked (`import_anyway`);
-- "Wrong book" blocklists it, fails it and searches again.
ALTER TABLE downloads ADD COLUMN held TEXT
    CHECK (held IS NULL OR length(held) BETWEEN 1 AND 500);
ALTER TABLE downloads ADD COLUMN import_anyway INTEGER NOT NULL DEFAULT 0
    CHECK (import_anyway IN (0, 1));
