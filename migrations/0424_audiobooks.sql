-- no-transaction
-- Audiobooks: an edition may be an audio file, or a folder of them (its parts, in order), with
-- how long it runs. Widening the format check means rebuilding book_editions, as 0420 rebuilt
-- libraries: foreign keys off around it, and the legacy rename, so the tables naming
-- book_editions (credits, pages, chapters, progress) name the new one once it's renamed.
--
-- An audiobook's parts are the files it's in: one for an M4B, several for a folder of MP3s.
-- Its chapters are the file's own (M4B chapters, ID3 CHAP frames), or one per part when the
-- files have none. Stream links let a player that can't send a header fetch a part, as music's
-- do. Nothing on disk is ever written.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;
CREATE TABLE book_editions_new (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries (id),
    rel_path TEXT NOT NULL,
    -- images is a folder of images, audio a folder of audio files; mobi and azw3 are listed
    -- but not read.
    format TEXT NOT NULL
        CHECK (format IN ('epub', 'pdf', 'cbz', 'cbr', 'cb7', 'images', 'mobi', 'azw3',
            'm4b', 'm4a', 'mp3', 'ogg', 'opus', 'flac', 'audio')),
    size INTEGER NOT NULL CHECK (size >= 0),
    modified_at INTEGER NOT NULL,
    first_seen_generation INTEGER NOT NULL,
    seen_generation INTEGER NOT NULL,
    missing_since INTEGER,
    read_version INTEGER NOT NULL,
    read_error TEXT,
    drm INTEGER NOT NULL DEFAULT 0 CHECK (drm IN (0, 1)),
    work_id INTEGER NOT NULL REFERENCES book_works (id),
    title TEXT NOT NULL,
    language TEXT,
    isbn TEXT CHECK (isbn IS NULL OR (length(isbn) = 13 AND isbn NOT GLOB '*[^0-9]*')),
    publisher TEXT,
    published TEXT,
    description TEXT,
    subjects TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(subjects)),
    reading_direction TEXT CHECK (reading_direction IN ('ltr', 'rtl')),
    age_rating INTEGER CHECK (age_rating BETWEEN 0 AND 18),
    pages INTEGER CHECK (pages >= 0),
    cover TEXT,
    -- An audiobook's length, all its parts together; NULL for text and comics.
    duration_seconds REAL CHECK (duration_seconds >= 0),
    UNIQUE (library_id, rel_path)
) STRICT;
INSERT INTO book_editions_new (id, library_id, rel_path, format, size, modified_at,
    first_seen_generation, seen_generation, missing_since, read_version, read_error, drm,
    work_id, title, language, isbn, publisher, published, description, subjects,
    reading_direction, age_rating, pages, cover)
SELECT id, library_id, rel_path, format, size, modified_at, first_seen_generation,
    seen_generation, missing_since, read_version, read_error, drm, work_id, title, language,
    isbn, publisher, published, description, subjects, reading_direction, age_rating, pages,
    cover
FROM book_editions;
DROP TABLE book_editions;
ALTER TABLE book_editions_new RENAME TO book_editions;
CREATE INDEX book_editions_by_work ON book_editions (work_id);

-- An audiobook's files in order: the file itself for one file (name ''), else each file's path
-- in the edition's folder, with its size, and its length and codec as ffprobe gives them.
CREATE TABLE book_audio_parts (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    name TEXT NOT NULL,
    size INTEGER NOT NULL CHECK (size >= 0),
    duration_seconds REAL NOT NULL CHECK (duration_seconds >= 0),
    codec TEXT,
    PRIMARY KEY (edition_id, number)
) STRICT;

-- An audiobook's chapters in order: its title, the part it starts in, and where in that part
-- it starts and how long it runs, in seconds.
CREATE TABLE book_audio_chapters (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    title TEXT,
    part INTEGER NOT NULL CHECK (part >= 0),
    start_seconds REAL NOT NULL CHECK (start_seconds >= 0),
    duration_seconds REAL NOT NULL CHECK (duration_seconds >= 0),
    PRIMARY KEY (edition_id, number),
    FOREIGN KEY (edition_id, part) REFERENCES book_audio_parts (edition_id, number)
        ON DELETE CASCADE
) STRICT;

-- A link to one part of an audiobook that carries its own token, for players that can't send
-- a header; as music_streams, it ends with the session or key that asked, and after a day.
CREATE TABLE book_streams (
    id INTEGER PRIMARY KEY,
    token_hash BLOB NOT NULL UNIQUE,
    token_id INTEGER NOT NULL REFERENCES tokens (id) ON DELETE CASCADE,
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    part INTEGER NOT NULL CHECK (part >= 0),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;
CREATE INDEX book_streams_expiry ON book_streams (expires_at);
CREATE INDEX book_streams_by_token ON book_streams (token_id);
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
