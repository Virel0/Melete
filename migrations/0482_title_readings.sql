-- Music titles' and names' readings in Latin letters and their English, shown beside them and
-- found by search (src/title_readings.rs). Each is NULL until worked out, and '' when there is
-- none (Latin text, nothing to read, nothing LibreTranslate could add). `reading_key` is a row's
-- readings and English folded for search, NULL until worked out again after either changes.
ALTER TABLE music_tracks ADD COLUMN title_reading TEXT;
ALTER TABLE music_tracks ADD COLUMN artist_reading TEXT;
ALTER TABLE music_tracks ADD COLUMN title_english TEXT;
ALTER TABLE music_tracks ADD COLUMN artist_english TEXT;
ALTER TABLE music_tracks ADD COLUMN reading_key TEXT;
ALTER TABLE music_albums ADD COLUMN title_reading TEXT;
ALTER TABLE music_albums ADD COLUMN artist_reading TEXT;
ALTER TABLE music_albums ADD COLUMN title_english TEXT;
ALTER TABLE music_albums ADD COLUMN artist_english TEXT;
ALTER TABLE music_albums ADD COLUMN reading_key TEXT;
ALTER TABLE music_artists ADD COLUMN name_reading TEXT;
ALTER TABLE music_artists ADD COLUMN name_english TEXT;
ALTER TABLE music_artists ADD COLUMN reading_key TEXT;

-- What's left to work out, so a pass with nothing to do is cheap.
CREATE INDEX music_tracks_unread ON music_tracks (id) WHERE title_reading IS NULL;
CREATE INDEX music_albums_unread ON music_albums (id) WHERE title_reading IS NULL;
CREATE INDEX music_artists_unread ON music_artists (id) WHERE name_reading IS NULL;
CREATE INDEX music_tracks_untranslated ON music_tracks (id)
    WHERE title_english IS NULL OR artist_english IS NULL;
CREATE INDEX music_albums_untranslated ON music_albums (id)
    WHERE title_english IS NULL OR artist_english IS NULL;
CREATE INDEX music_artists_untranslated ON music_artists (id) WHERE name_english IS NULL;
CREATE INDEX music_tracks_reading_unkeyed ON music_tracks (id) WHERE reading_key IS NULL;
CREATE INDEX music_albums_reading_unkeyed ON music_albums (id) WHERE reading_key IS NULL;
CREATE INDEX music_artists_reading_unkeyed ON music_artists (id) WHERE reading_key IS NULL;

-- LibreTranslate's English for each text sent, kept by the text, so a name on many tracks is
-- sent once and a changed title is a new text. A failed one has no English yet and is tried
-- again from `retry_at`, later after each failure; '' is an answer that added nothing.
CREATE TABLE music_title_translations (
    source TEXT PRIMARY KEY NOT NULL CHECK (source <> ''),
    english TEXT,
    failures INTEGER NOT NULL DEFAULT 0 CHECK (failures >= 0),
    retry_at INTEGER,
    translated_at INTEGER,
    CHECK ((english IS NULL) = (translated_at IS NULL)),
    CHECK (english IS NOT NULL OR retry_at IS NOT NULL)
) STRICT;

-- Changed text is read and translated afresh.
CREATE TRIGGER music_tracks_readings_changed AFTER UPDATE OF title, artist ON music_tracks
WHEN OLD.title IS NOT NEW.title OR OLD.artist IS NOT NEW.artist
BEGIN
    UPDATE music_tracks SET title_reading = NULL, artist_reading = NULL, title_english = NULL,
        artist_english = NULL, reading_key = NULL
    WHERE id = NEW.id;
END;

-- An album's tracks are read with its title and artist beside them, so they're read again too.
CREATE TRIGGER music_albums_readings_changed AFTER UPDATE OF title, artist_name ON music_albums
WHEN OLD.title IS NOT NEW.title OR OLD.artist_name IS NOT NEW.artist_name
BEGIN
    UPDATE music_albums SET title_reading = NULL, artist_reading = NULL, title_english = NULL,
        artist_english = NULL, reading_key = NULL
    WHERE id = NEW.id;
    UPDATE music_tracks SET title_reading = NULL, artist_reading = NULL, reading_key = NULL
    WHERE album_id = NEW.id;
END;

CREATE TRIGGER music_artists_readings_changed AFTER UPDATE OF name ON music_artists
WHEN OLD.name IS NOT NEW.name
BEGIN
    UPDATE music_artists SET name_reading = NULL, name_english = NULL, reading_key = NULL
    WHERE id = NEW.id;
END;
