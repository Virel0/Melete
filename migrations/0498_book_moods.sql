-- The mood of a book's or comic's chapters and scenes, as an admin set them by hand, for the
-- reader apps to set their light and sound by. Each starts at a chapter of a book (`part`, as
-- `book_chapters` counts them) or a page of a comic (as `book_pages` does), at one of the
-- chapter's blocks, and lasts until the next one or the chapter's end.
CREATE TABLE book_moods (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    part INTEGER NOT NULL CHECK (part >= 0),
    -- 0 for the chapter's start, and for a page.
    block INTEGER NOT NULL CHECK (block >= 0),
    mood TEXT NOT NULL
        CHECK (mood IN ('calm', 'warm', 'joyful', 'sad', 'tense', 'dark', 'eerie', 'grand')),
    -- 1 faint, 2 clear, 3 strong.
    intensity INTEGER NOT NULL CHECK (intensity BETWEEN 1 AND 3),
    PRIMARY KEY (edition_id, part, block)
) STRICT, WITHOUT ROWID;
