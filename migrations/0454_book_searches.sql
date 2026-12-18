-- no-transaction
-- Searching indexers for wanted books, audiobooks and comics, and downloading what's found.
--
-- A search can now be for a wanted book or comic, so its table is rebuilt to widen the check
-- that a search has exactly one target, as 0037 did: foreign keys off, and the legacy rename,
-- so what points at searches (release_decisions, downloads, title events) names the new table.
-- Its trigger goes with the old table and is made again as it was. A book or comic search
-- decides with the book release rules, so it names no profile.
PRAGMA foreign_keys = OFF;
PRAGMA legacy_alter_table = ON;
BEGIN;
CREATE TABLE searches_new (
    id INTEGER PRIMARY KEY,
    wanted_movie_id INTEGER REFERENCES wanted_movies (id) ON DELETE CASCADE,
    wanted_series_id INTEGER REFERENCES wanted_series (id) ON DELETE CASCADE,
    wanted_album_id INTEGER REFERENCES wanted_albums (id) ON DELETE CASCADE,
    wanted_song_id INTEGER REFERENCES wanted_songs (id) ON DELETE CASCADE,
    wanted_book_id INTEGER REFERENCES wanted_books (id) ON DELETE CASCADE,
    wanted_comic_id INTEGER REFERENCES wanted_comics (id) ON DELETE CASCADE,
    -- For series: the season searched, and the episode unless it was a season search.
    season INTEGER,
    episode INTEGER,
    profile_id INTEGER REFERENCES quality_profiles (id) ON DELETE SET NULL,
    -- An album's or a song's profile, which isn't a video one.
    music_profile_id INTEGER REFERENCES music_profiles (id) ON DELETE SET NULL,
    searched_at INTEGER NOT NULL,
    -- Each indexer asked: [{"indexer_id", "name", "results", "error"}].
    indexers TEXT NOT NULL CHECK (json_valid(indexers)),
    rss_sync_id INTEGER REFERENCES rss_syncs (id) ON DELETE CASCADE,
    -- How asking slskd went: {"results", "error"}; NULL when it wasn't asked.
    soulseek TEXT CHECK (soulseek IS NULL OR json_valid(soulseek)),
    left_out_tmdb_id INTEGER
        CHECK (left_out_tmdb_id IS NULL OR (season IS NULL AND episode IS NULL)),
    CHECK ((wanted_movie_id IS NOT NULL) + (wanted_series_id IS NOT NULL)
           + (wanted_album_id IS NOT NULL) + (wanted_song_id IS NOT NULL)
           + (wanted_book_id IS NOT NULL) + (wanted_comic_id IS NOT NULL) = 1),
    CHECK (wanted_series_id IS NOT NULL OR (season IS NULL AND episode IS NULL)),
    CHECK (episode IS NULL OR season IS NOT NULL),
    CHECK (wanted_album_id IS NOT NULL OR wanted_song_id IS NOT NULL OR music_profile_id IS NULL),
    CHECK ((wanted_album_id IS NULL AND wanted_song_id IS NULL) OR profile_id IS NULL),
    CHECK ((wanted_book_id IS NULL AND wanted_comic_id IS NULL) OR profile_id IS NULL)
) STRICT;
INSERT INTO searches_new (id, wanted_movie_id, wanted_series_id, wanted_album_id,
    wanted_song_id, season, episode, profile_id, music_profile_id, searched_at, indexers,
    rss_sync_id, soulseek, left_out_tmdb_id)
SELECT id, wanted_movie_id, wanted_series_id, wanted_album_id, wanted_song_id, season, episode,
    profile_id, music_profile_id, searched_at, indexers, rss_sync_id, soulseek, left_out_tmdb_id
FROM searches;
DROP TABLE searches;
ALTER TABLE searches_new RENAME TO searches;
CREATE INDEX searches_by_movie ON searches (wanted_movie_id);
CREATE INDEX searches_by_series ON searches (wanted_series_id);
CREATE INDEX searches_by_album ON searches (wanted_album_id);
CREATE INDEX searches_by_song ON searches (wanted_song_id);
CREATE INDEX searches_by_book ON searches (wanted_book_id);
CREATE INDEX searches_by_comic ON searches (wanted_comic_id);
CREATE TRIGGER title_events_searched AFTER INSERT ON searches WHEN NEW.rss_sync_id IS NULL
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, season, episode, search_id, message)
    SELECT NEW.searched_at, 'searched', t.service, t.key, t.title, NEW.season, NEW.episode, NEW.id,
           (SELECT coalesce(sum(json_extract(i.value, '$.results')), 0)
            FROM json_each(NEW.indexers) i) || ' results'
    FROM title_event_titles t
    WHERE (t.kind = 'movie' AND t.wanted_id = NEW.wanted_movie_id)
       OR (t.kind = 'series' AND t.wanted_id = NEW.wanted_series_id)
       OR (t.kind = 'album' AND t.wanted_id = NEW.wanted_album_id)
       OR (t.kind = 'song' AND t.wanted_id = NEW.wanted_song_id);
END;

-- A download can be for a wanted book or comic; a comic's names the volumes it was taken for
-- in its decision.
ALTER TABLE downloads ADD COLUMN wanted_book_id INTEGER
    REFERENCES wanted_books (id) ON DELETE SET NULL;
ALTER TABLE downloads ADD COLUMN wanted_comic_id INTEGER
    REFERENCES wanted_comics (id) ON DELETE SET NULL;
CREATE INDEX downloads_by_book ON downloads (wanted_book_id);
CREATE INDEX downloads_by_comic ON downloads (wanted_comic_id);

-- At most one wanted title per download, books and comics included; 0038's triggers are
-- replaced.
DROP TRIGGER downloads_one_title_insert;
DROP TRIGGER downloads_one_title_update;
CREATE TRIGGER downloads_one_title_insert BEFORE INSERT ON downloads
WHEN (NEW.wanted_movie_id IS NOT NULL) + (NEW.wanted_series_id IS NOT NULL)
     + (NEW.wanted_album_id IS NOT NULL) + (NEW.wanted_song_id IS NOT NULL)
     + (NEW.wanted_book_id IS NOT NULL) + (NEW.wanted_comic_id IS NOT NULL) > 1
BEGIN
    SELECT RAISE(ABORT, 'a download is for one wanted title');
END;
CREATE TRIGGER downloads_one_title_update BEFORE UPDATE ON downloads
WHEN (NEW.wanted_movie_id IS NOT NULL) + (NEW.wanted_series_id IS NOT NULL)
     + (NEW.wanted_album_id IS NOT NULL) + (NEW.wanted_song_id IS NOT NULL)
     + (NEW.wanted_book_id IS NOT NULL) + (NEW.wanted_comic_id IS NOT NULL) > 1
BEGIN
    SELECT RAISE(ABORT, 'a download is for one wanted title');
END;

-- The Pirate Bay is searched for ebooks, comics and audiobooks too (its E-books, Comics and
-- Audio books), and Nyaa for manga (its English-translated Literature): their own categories
-- are read as Torznab's, as their video ones are.
UPDATE indexers SET categories = (
    SELECT json_group_array(value) FROM (
        SELECT value FROM json_each(indexers.categories)
        UNION SELECT value FROM json_each('[3030, 7020, 7030]') ORDER BY value))
WHERE kind = 'apibay';
UPDATE indexers SET categories = (
    SELECT json_group_array(value) FROM (
        SELECT value FROM json_each(indexers.categories)
        UNION SELECT value FROM json_each('[7030]') ORDER BY value))
WHERE kind = 'nyaa';
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
