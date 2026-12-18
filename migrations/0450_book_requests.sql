-- no-transaction
-- Requests for books, audiobooks and comics, and the wanted lists they join once approved.
--
-- A book or an audiobook is asked for by its title and author, and wanted as one work of
-- that kind; its key is the work key a library scan gives it (name:<author>␟<title>, both
-- folded), so what's in a library already is found by the same key. A comic is asked for as
-- a series: all of it, from a volume on, or some volumes; a manga's colour (coloured,
-- black-and-white or either) is part of what's asked for. Each request has a language.
--
-- Widening the requests' kind check means rebuilding the table, as 0420 rebuilt libraries:
-- foreign keys off around it, and the legacy rename, so playlist imports' tracks name the new
-- table once it's renamed. The index that keeps one open request per user and thing is made
-- again with the author beside the artist.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;

-- A book or an audiobook to have, by its title and author.
CREATE TABLE wanted_books (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('book', 'audiobook')),
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    author TEXT NOT NULL CHECK (length(author) BETWEEN 1 AND 300),
    -- The work key: name:<author folded>␟<title folded>.
    key TEXT NOT NULL,
    -- ISBN-13, when it was asked for by one.
    isbn TEXT CHECK (isbn IS NULL OR (length(isbn) = 13 AND isbn NOT GLOB '*[^0-9]*')),
    -- A language code ("en", "pt-BR"); NULL for any.
    language TEXT,
    library_id INTEGER REFERENCES libraries (id) ON DELETE SET NULL,
    monitored INTEGER NOT NULL CHECK (monitored IN (0, 1)),
    added_at INTEGER NOT NULL,
    UNIQUE (kind, key)
) STRICT;

-- A comic or manga series to have: all of it, its volumes from one on, or only the volumes
-- listed in wanted_comic_volumes (which are wanted whatever `wants` says).
CREATE TABLE wanted_comics (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    -- The series key: its name folded, as book_series' is.
    key TEXT NOT NULL UNIQUE,
    manga INTEGER NOT NULL CHECK (manga IN (0, 1)),
    -- For a manga: colour, black_and_white or either.
    colour TEXT CHECK (colour IN ('colour', 'black_and_white', 'either')),
    language TEXT,
    library_id INTEGER REFERENCES libraries (id) ON DELETE SET NULL,
    monitored INTEGER NOT NULL CHECK (monitored IN (0, 1)),
    wants TEXT NOT NULL CHECK (wants IN ('all', 'from', 'listed')),
    -- From which volume, as written and as a number, when it wants volumes from one on.
    from_volume TEXT,
    from_order REAL,
    -- Whether volumes that come out later are wanted too.
    follow_new INTEGER NOT NULL CHECK (follow_new IN (0, 1)),
    added_at INTEGER NOT NULL,
    CHECK ((wants = 'from') = (from_volume IS NOT NULL AND from_order IS NOT NULL)),
    CHECK (manga = 1 OR colour IS NULL)
) STRICT;

-- Volumes of a wanted comic asked for one by one: as written ("3", "10.5"), and as a number.
CREATE TABLE wanted_comic_volumes (
    comic_id INTEGER NOT NULL REFERENCES wanted_comics (id) ON DELETE CASCADE,
    number TEXT NOT NULL,
    number_order REAL NOT NULL,
    PRIMARY KEY (comic_id, number)
) STRICT;

-- Where approved book requests go, by kind; manga has its own, as it often has a library of
-- its own, and its colour when the requester has no preference.
CREATE TABLE book_request_defaults (
    kind TEXT PRIMARY KEY CHECK (kind IN ('books', 'audiobooks', 'comics', 'manga')),
    library_id INTEGER REFERENCES libraries (id) ON DELETE SET NULL,
    colour TEXT CHECK (colour IN ('colour', 'black_and_white', 'either')),
    CHECK (kind = 'manga' OR colour IS NULL)
) STRICT;

CREATE TABLE requests_new (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('movie', 'series', 'artist', 'album', 'song', 'book',
        'audiobook', 'comic')),
    tmdb_id INTEGER,
    season INTEGER CHECK (season IS NULL OR season >= 0),
    mb_artist_id TEXT,
    mb_release_group_id TEXT,
    mb_recording_id TEXT,
    -- As shown: the title (a comic's series), its year, and for music its artist.
    title TEXT NOT NULL,
    year INTEGER,
    artist TEXT,
    poster TEXT,
    state TEXT NOT NULL CHECK (state IN ('requested', 'approved', 'declined')),
    reason TEXT,
    wanted_movie_id INTEGER REFERENCES wanted_movies (id) ON DELETE SET NULL,
    wanted_series_id INTEGER REFERENCES wanted_series (id) ON DELETE SET NULL,
    wanted_artist_id INTEGER REFERENCES wanted_artists (id) ON DELETE SET NULL,
    wanted_album_id INTEGER REFERENCES wanted_albums (id) ON DELETE SET NULL,
    wanted_song_id INTEGER REFERENCES wanted_songs (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    decided_at INTEGER,
    decided_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    anime INTEGER CHECK (anime IN (0, 1)),
    -- A book's or audiobook's author.
    author TEXT,
    isbn TEXT CHECK (isbn IS NULL OR (length(isbn) = 13 AND isbn NOT GLOB '*[^0-9]*')),
    -- The language asked for; NULL for any.
    language TEXT,
    -- A comic's volumes: listed (a JSON array of numbers as written), or from one on; neither
    -- for all of it. Whether later volumes are wanted too, whether it's a manga, and a
    -- manga's colour.
    volumes TEXT CHECK (volumes IS NULL OR json_valid(volumes)),
    from_volume TEXT,
    follow INTEGER CHECK (follow IN (0, 1)),
    manga INTEGER CHECK (manga IN (0, 1)),
    colour TEXT CHECK (colour IN ('colour', 'black_and_white', 'either')),
    wanted_book_id INTEGER REFERENCES wanted_books (id) ON DELETE SET NULL,
    wanted_comic_id INTEGER REFERENCES wanted_comics (id) ON DELETE SET NULL,
    CHECK ((kind IN ('movie', 'series')) = (tmdb_id IS NOT NULL)),
    CHECK (kind = 'series' OR season IS NULL),
    CHECK (kind != 'artist' OR mb_artist_id IS NOT NULL),
    CHECK (kind != 'album' OR mb_release_group_id IS NOT NULL),
    CHECK (state = 'declined' OR reason IS NULL),
    CHECK ((state = 'requested') = (decided_at IS NULL)),
    CHECK ((kind IN ('book', 'audiobook')) = (author IS NOT NULL)),
    CHECK (kind = 'comic' OR (volumes IS NULL AND from_volume IS NULL AND follow IS NULL
        AND manga IS NULL)),
    CHECK (volumes IS NULL OR from_volume IS NULL),
    CHECK (manga = 1 OR colour IS NULL)
) STRICT;
INSERT INTO requests_new (id, user_id, kind, tmdb_id, season, mb_artist_id,
    mb_release_group_id, mb_recording_id, title, year, artist, poster, state, reason,
    wanted_movie_id, wanted_series_id, wanted_artist_id, wanted_album_id, wanted_song_id,
    created_at, decided_at, decided_by, anime)
SELECT id, user_id, kind, tmdb_id, season, mb_artist_id, mb_release_group_id, mb_recording_id,
    title, year, artist, poster, state, reason, wanted_movie_id, wanted_series_id,
    wanted_artist_id, wanted_album_id, wanted_song_id, created_at, decided_at, decided_by, anime
FROM requests;
DROP TABLE requests;
ALTER TABLE requests_new RENAME TO requests;
CREATE INDEX requests_by_user ON requests (user_id, created_at);
CREATE INDEX requests_by_state ON requests (state);
-- One open request a user has for the same thing; a declined one can be asked again.
CREATE UNIQUE INDEX requests_once ON requests (
    user_id, kind, coalesce(tmdb_id, -1), coalesce(season, -1),
    coalesce(mb_recording_id, mb_release_group_id, mb_artist_id,
             lower(title || '␟' || coalesce(artist, author, '')))
) WHERE state != 'declined';

-- A person's own colour for manga they ask for; NULL follows the admins' default.
CREATE TABLE user_reading (
    user_id INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    manga_colour TEXT CHECK (manga_colour IN ('colour', 'black_and_white', 'either'))
) STRICT;
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
