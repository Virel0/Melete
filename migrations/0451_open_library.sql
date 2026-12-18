-- Books found on Open Library, for requests.
--
-- A search's works are kept, so a request can name one by its id and take its title, first
-- author and editions' ISBNs from what Open Library said rather than from the client. Works
-- no request names are forgotten 30 days after a search last listed them.
CREATE TABLE open_library_works (
    -- Open Library's work id: OL, digits, W.
    id TEXT PRIMARY KEY CHECK (id GLOB 'OL[0-9]*W' AND length(id) BETWEEN 3 AND 13),
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    author TEXT NOT NULL CHECK (length(author) BETWEEN 1 AND 300),
    year INTEGER,
    -- Its editions' ISBN-13s, a JSON array.
    isbns TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(isbns) AND json_type(isbns) = 'array'),
    -- Unix seconds a search last listed it.
    seen_at INTEGER NOT NULL
) STRICT;

-- The work a book or audiobook request names, when it was found on Open Library.
ALTER TABLE requests ADD COLUMN ol_work_id TEXT
    CHECK (ol_work_id IS NULL OR (kind IN ('book', 'audiobook') AND ol_work_id GLOB 'OL[0-9]*W'));
ALTER TABLE wanted_books ADD COLUMN ol_work_id TEXT
    CHECK (ol_work_id IS NULL OR ol_work_id GLOB 'OL[0-9]*W');

-- A wanted book's editions' ISBNs, beside the one it was asked for by: what a download is
-- checked against.
CREATE TABLE wanted_book_isbns (
    wanted_book_id INTEGER NOT NULL REFERENCES wanted_books (id) ON DELETE CASCADE,
    isbn TEXT NOT NULL CHECK (length(isbn) = 13 AND isbn NOT GLOB '*[^0-9]*'),
    PRIMARY KEY (wanted_book_id, isbn)
) STRICT;
