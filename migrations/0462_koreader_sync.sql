-- KOReader's name for each book file: the MD5 of samples of its bytes, read once per file as
-- it was then (size and last change), so a position KOReader syncs lands on the right edition.
-- No name when the file couldn't be read as it was then: it isn't read again until it changes.
CREATE TABLE koreader_documents (
    edition_id INTEGER PRIMARY KEY REFERENCES book_editions (id) ON DELETE CASCADE,
    document TEXT CHECK (document IS NULL OR length(document) = 32),
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL
) STRICT;
CREATE INDEX koreader_documents_by_document ON koreader_documents (document);

-- Each person's place in each document as KOReader last synced it: its own position (a page
-- number, or a place in the text), the progress through the whole, the device, and when, in
-- Unix seconds.
CREATE TABLE koreader_progress (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    document TEXT NOT NULL CHECK (length(document) = 32),
    progress TEXT NOT NULL CHECK (length(progress) BETWEEN 1 AND 500),
    percentage REAL NOT NULL CHECK (percentage BETWEEN 0 AND 1),
    device TEXT NOT NULL CHECK (length(device) <= 100),
    device_id TEXT NOT NULL CHECK (length(device_id) <= 100),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, document)
) STRICT;
