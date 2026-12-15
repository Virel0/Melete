-- A book's chapters, read at scan time so the reader app lays out its table of contents and
-- reading time before it opens a chapter: each chapter's title (NULL for what comes before the
-- first titled one), the documents in the EPUB it spans (paths in the archive, as a JSON
-- array, in reading order), and its words and images. Books read before this have none until
-- they're read again.
CREATE TABLE book_chapters (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    title TEXT,
    parts TEXT NOT NULL CHECK (json_valid(parts) AND json_type(parts) = 'array'
        AND json_array_length(parts) > 0),
    words INTEGER NOT NULL CHECK (words >= 0),
    images INTEGER NOT NULL CHECK (images >= 0),
    PRIMARY KEY (edition_id, number)
) STRICT;
