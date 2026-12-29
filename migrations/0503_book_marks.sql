-- Each person's bookmarks and highlights in books and comics, as their reader apps made them:
-- the id the device gave it, its place (the chapter or page as the manifest names it, and in a
-- chapter the block and the character in it), and for a highlight the words, a few on either
-- side, its colour and note. The newest change to a mark wins. Private to the person, and gone
-- with them or with the edition.
CREATE TABLE book_marks (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- A UUID in lower case, unique to the person only.
    id TEXT NOT NULL CHECK (length(id) = 36),
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    kind TEXT CHECK (kind IN ('bookmark', 'highlight')),
    href TEXT CHECK (length(href) BETWEEN 1 AND 200),
    start_block INTEGER CHECK (start_block >= 0),
    start_offset INTEGER CHECK (start_offset >= 0),
    end_block INTEGER CHECK (end_block >= 0),
    end_offset INTEGER CHECK (end_offset >= 0),
    text TEXT CHECK (length(text) <= 4000),
    text_before TEXT CHECK (length(text_before) <= 200),
    text_after TEXT CHECK (length(text_after) <= 200),
    colour TEXT CHECK (colour IN ('yellow', 'green', 'blue', 'pink', 'purple')),
    note TEXT CHECK (length(note) <= 4000),
    -- When it was changed, in Unix milliseconds by the device's clock.
    updated_at INTEGER NOT NULL CHECK (updated_at >= 0),
    -- The time its device gave, when that was ahead of the server's clock and `updated_at` is
    -- when it came instead: the same change sent again is told by it.
    ahead_at INTEGER,
    -- When its deletion came, in Unix milliseconds by the server's clock. A deleted mark keeps
    -- its id alone, so other devices hear of it, and none of its words.
    deleted_at INTEGER,
    -- Its place in the order the person's changes came in: what a device's cursor counts.
    seq INTEGER NOT NULL,
    -- Whether its edition was out of the person's sight when a device last asked for changes:
    -- once back, the mark is a change again, since that device's cursor went past it.
    away INTEGER NOT NULL DEFAULT 0 CHECK (away IN (0, 1)),
    PRIMARY KEY (user_id, id),
    CHECK ((start_block IS NULL) = (start_offset IS NULL)),
    CHECK ((end_block IS NULL) = (end_offset IS NULL)),
    CHECK (CASE
        WHEN deleted_at IS NOT NULL THEN
            coalesce(kind, href, start_block, end_block, text, text_before, text_after, colour,
                note) IS NULL AND away = 0
        WHEN kind = 'highlight' THEN
            href IS NOT NULL AND text IS NOT NULL AND colour IS NOT NULL
            AND start_block IS NOT NULL AND end_block IS NOT NULL
            AND (start_block, start_offset) < (end_block, end_offset)
        ELSE kind IS NOT NULL AND href IS NOT NULL
            AND coalesce(end_block, colour, note) IS NULL
    END)
) STRICT;
CREATE UNIQUE INDEX book_marks_in_order ON book_marks (user_id, seq);
CREATE INDEX book_marks_by_edition ON book_marks (edition_id, user_id);

-- Where each person's order of changes has got to, and the last deletion no longer kept: a
-- device whose cursor is before that one may have missed it.
CREATE TABLE book_mark_orders (
    user_id INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- Which order this is, in Unix milliseconds: when it began, or when the database last went
    -- back to a copy. Cursors from another one count other changes.
    began_at INTEGER NOT NULL,
    last INTEGER NOT NULL CHECK (last >= 0),
    forgotten INTEGER NOT NULL DEFAULT 0 CHECK (forgotten BETWEEN 0 AND last)
) STRICT;
