-- An ebook and its audiobook as one: what the local speech to text heard in each audiobook, and
-- when each sentence of the ebook is read in it.

-- How far each audiobook has been heard, by which model, as its files were then: hours of
-- reading that carry on where they stopped.
CREATE TABLE audiobook_hearing (
    edition_id INTEGER PRIMARY KEY REFERENCES book_editions (id) ON DELETE CASCADE,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    model TEXT NOT NULL CHECK (length(model) > 0),
    state TEXT NOT NULL CHECK (state IN ('hearing', 'heard', 'failed')),
    -- The part it's at, and how many seconds of it are heard.
    part INTEGER NOT NULL CHECK (part >= 0),
    seconds REAL NOT NULL CHECK (seconds >= 0),
    -- The language heard, once anyone has spoken.
    language TEXT,
    error TEXT,
    updated_at INTEGER NOT NULL,
    CHECK ((state = 'failed') = (error IS NOT NULL))
) STRICT;

-- What was heard: lines of speech, and the moments nobody speaks (no text), each in its part.
CREATE TABLE audiobook_lines (
    edition_id INTEGER NOT NULL REFERENCES audiobook_hearing (edition_id) ON DELETE CASCADE,
    part INTEGER NOT NULL CHECK (part >= 0),
    start_seconds REAL NOT NULL CHECK (start_seconds >= 0),
    end_seconds REAL NOT NULL CHECK (end_seconds >= start_seconds),
    text TEXT
) STRICT;
CREATE INDEX audiobook_lines_in_order ON audiobook_lines (edition_id, part, start_seconds);

-- Each ebook matched to an audiobook of the same work, as both files were then: how many
-- sentences it has and how many are read aloud; none when the recording isn't of this text.
CREATE TABLE read_along (
    ebook_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    audiobook_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    ebook_size INTEGER NOT NULL,
    ebook_modified_at INTEGER NOT NULL,
    heard_at INTEGER NOT NULL,
    sentences INTEGER NOT NULL CHECK (sentences >= 0),
    timed INTEGER NOT NULL CHECK (timed BETWEEN 0 AND sentences),
    PRIMARY KEY (ebook_id, audiobook_id)
) STRICT, WITHOUT ROWID;

-- The sentences read aloud in each chapter, in order, as a JSON array of
-- [block, from character, to character, part, from second, to second].
CREATE TABLE read_along_chapters (
    ebook_id INTEGER NOT NULL,
    audiobook_id INTEGER NOT NULL,
    chapter INTEGER NOT NULL CHECK (chapter >= 0),
    sentences TEXT NOT NULL CHECK (json_valid(sentences) AND json_type(sentences) = 'array'
        AND json_array_length(sentences) > 0),
    PRIMARY KEY (ebook_id, audiobook_id, chapter),
    FOREIGN KEY (ebook_id, audiobook_id) REFERENCES read_along (ebook_id, audiobook_id)
        ON DELETE CASCADE
) STRICT;
