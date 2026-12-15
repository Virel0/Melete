-- no-transaction
-- Books, audiobooks and comics: three more kinds of library, and what a scan of one records.
-- A work is a book as an idea; its editions are the files that hold it (an EPUB, a PDF, a
-- CBZ, a folder of images, later an audiobook), so an ebook and its audiobook in two libraries
-- are one work. Nothing on disk is ever written.
--
-- Widening the kind check means rebuilding libraries, as 0022 did, with foreign keys off
-- around it. The rename is the legacy kind, which leaves the view and triggers naming
-- libraries as they are, so they name the new table once it's renamed (the modern rename
-- refuses, as the old table is gone by then). A comics library may have the category manga:
-- its comics read right to left unless their own file says otherwise.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;
CREATE TABLE libraries_new (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL
        CHECK (kind IN ('movies', 'shows', 'music', 'books', 'audiobooks', 'comics')),
    path TEXT NOT NULL,
    -- Bumped by every scan; rows not stamped with the latest one were not found by it.
    scan_generation INTEGER NOT NULL DEFAULT 0,
    last_scan_at INTEGER,
    category TEXT CHECK (category IS NULL
        OR (category IN ('anime', 'kids') AND kind IN ('movies', 'shows'))
        OR (category = 'manga' AND kind = 'comics')),
    unreachable_since INTEGER,
    unreachable_why TEXT
) STRICT;
INSERT INTO libraries_new (id, name, kind, path, scan_generation, last_scan_at, category,
    unreachable_since, unreachable_why)
SELECT id, name, kind, path, scan_generation, last_scan_at, category, unreachable_since,
    unreachable_why
FROM libraries;
DROP TABLE libraries;
ALTER TABLE libraries_new RENAME TO libraries;

-- A person who wrote, drew, translated or read a book, shared across libraries; keyed by the
-- name folded (letters and digits, lower case, accents gone).
CREATE TABLE book_people (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL
) STRICT;

-- A series of books or comics, shared across libraries; keyed by its name folded.
CREATE TABLE book_series (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL
) STRICT;

-- A book as an idea, whichever files hold it. Keyed by its series and number for a comic, else
-- by its first author and title folded; a file with neither is a work of its own
-- (file:<library id>:<path>).
CREATE TABLE book_works (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    series_id INTEGER REFERENCES book_series (id),
    -- Its place in the series as written ("3", "10.5"), and as a number for sorting.
    series_number TEXT,
    series_order REAL,
    CHECK (series_id IS NOT NULL OR series_number IS NULL)
) STRICT;

-- One file (or, for comics, one folder of images) holding a work.
CREATE TABLE book_editions (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries (id),
    rel_path TEXT NOT NULL,
    -- images is a folder of images; mobi and azw3 are listed but not read.
    format TEXT NOT NULL
        CHECK (format IN ('epub', 'pdf', 'cbz', 'cbr', 'cb7', 'images', 'mobi', 'azw3')),
    -- For a folder, its images' sizes added up and the newest time among them.
    size INTEGER NOT NULL CHECK (size >= 0),
    modified_at INTEGER NOT NULL,
    first_seen_generation INTEGER NOT NULL,
    seen_generation INTEGER NOT NULL,
    missing_since INTEGER,
    -- Which reading of files the row has: raised when the reader learns something new, so
    -- files read before are read again.
    read_version INTEGER NOT NULL,
    -- Why the file couldn't be read, or why it isn't read; NULL when it was.
    read_error TEXT,
    -- Copy protection: such a file is listed and never served.
    drm INTEGER NOT NULL DEFAULT 0 CHECK (drm IN (0, 1)),
    work_id INTEGER NOT NULL REFERENCES book_works (id),
    title TEXT NOT NULL,
    -- A BCP 47 code, as the file gives it.
    language TEXT,
    -- ISBN-13, from the file's identifiers.
    isbn TEXT CHECK (isbn IS NULL OR (length(isbn) = 13 AND isbn NOT GLOB '*[^0-9]*')),
    publisher TEXT,
    -- As the file gives it: a year, or a date.
    published TEXT,
    description TEXT,
    subjects TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(subjects)),
    -- ltr or rtl, when the file says.
    reading_direction TEXT CHECK (reading_direction IN ('ltr', 'rtl')),
    -- The age it's rated for (ComicInfo's AgeRating), when the file says.
    age_rating INTEGER CHECK (age_rating BETWEEN 0 AND 18),
    -- A comic's pages; NULL for text.
    pages INTEGER CHECK (pages >= 0),
    -- The cover inside the file: an archive entry or an image in the folder.
    cover TEXT,
    UNIQUE (library_id, rel_path)
) STRICT;
CREATE INDEX book_editions_by_work ON book_editions (work_id);

-- Who made an edition, in the order the file gives them.
CREATE TABLE book_credits (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES book_people (id),
    role TEXT NOT NULL CHECK (role IN ('author', 'illustrator', 'translator', 'editor',
        'narrator', 'colorist', 'letterer', 'cover')),
    position INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (edition_id, role, position)
) STRICT;
CREATE INDEX book_credits_by_person ON book_credits (person_id);

-- A comic's pages in reading order: the image's name in the archive or folder, what ComicInfo
-- says it is, whether it's a double page, and its chapter as the names give it.
CREATE TABLE book_pages (
    edition_id INTEGER NOT NULL REFERENCES book_editions (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    name TEXT NOT NULL,
    kind TEXT,
    double INTEGER NOT NULL DEFAULT 0 CHECK (double IN (0, 1)),
    chapter TEXT,
    PRIMARY KEY (edition_id, number)
) STRICT;
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
