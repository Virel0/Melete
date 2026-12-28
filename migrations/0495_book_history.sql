-- Wanted books, audiobooks and comics get a history as every other wanted title has: a service
-- of their own in title_events. SQLite can't change a CHECK in place, so the table is made
-- again with the same rows, as migration 0144 did; the triggers on other tables that write to
-- it name it, not its definition, so they keep working.
CREATE TABLE title_events_was AS SELECT * FROM title_events;
DROP TABLE title_events;
CREATE TABLE title_events (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('searched', 'grabbed', 'imported', 'failed', 'upgraded',
                                       'taken_off', 'blocklisted', 'extra_found', 'renamed',
                                       'set_aside', 'removed_from_deluge', 'reordered')),
    service TEXT NOT NULL CHECK (service IN ('movies', 'series', 'anime', 'music', 'books')),
    key TEXT NOT NULL,
    -- As it was called then.
    title TEXT NOT NULL,
    season INTEGER,
    episode INTEGER,
    search_id INTEGER REFERENCES searches (id) ON DELETE SET NULL,
    download_id INTEGER REFERENCES downloads (id) ON DELETE SET NULL,
    -- The release or file involved.
    release TEXT,
    message TEXT,
    -- As on downloads and searches: the episode named, while the order followed leaves it out.
    left_out_tmdb_id INTEGER
        CHECK (left_out_tmdb_id IS NULL OR (season IS NULL AND episode IS NULL))
) STRICT;
INSERT INTO title_events (id, at, kind, service, key, title, season, episode, search_id,
                          download_id, release, message, left_out_tmdb_id)
SELECT id, at, kind, service, key, title, season, episode, search_id, download_id, release,
       message, left_out_tmdb_id
FROM title_events_was;
DROP TABLE title_events_was;
CREATE INDEX title_events_by_service ON title_events (service, at);
CREATE INDEX title_events_by_title ON title_events (service, key, at);
CREATE INDEX title_events_by_time ON title_events (at);
CREATE TRIGGER title_events_kept_a_year AFTER INSERT ON title_events
BEGIN
    DELETE FROM title_events WHERE at < NEW.at - 365 * 24 * 3600;
END;

-- Each wanted book, audiobook and comic as history knows it: a kind and the key it's wanted by,
-- so its history outlasts being taken off and put back.
CREATE VIEW book_event_titles AS
    SELECT 'book' AS kind, w.id AS wanted_id, w.kind || ':' || w.key AS key,
           w.title || ' by ' || w.author AS title
    FROM wanted_books w
    UNION ALL
    SELECT 'comic', c.id, 'comic:' || c.key, c.title FROM wanted_comics c;

CREATE TRIGGER book_events_searched AFTER INSERT ON searches
WHEN NEW.rss_sync_id IS NULL
     AND (NEW.wanted_book_id IS NOT NULL OR NEW.wanted_comic_id IS NOT NULL)
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, search_id, message)
    SELECT NEW.searched_at, 'searched', 'books', t.key, t.title, NEW.id,
           ((SELECT coalesce(sum(json_extract(i.value, '$.results')), 0)
             FROM json_each(NEW.indexers) i)
            + coalesce(json_extract(NEW.soulseek, '$.results'), 0)) || ' results'
    FROM book_event_titles t
    WHERE (t.kind = 'book' AND t.wanted_id = NEW.wanted_book_id)
       OR (t.kind = 'comic' AND t.wanted_id = NEW.wanted_comic_id);
END;

CREATE TRIGGER book_events_grabbed AFTER INSERT ON downloads
WHEN NEW.wanted_book_id IS NOT NULL OR NEW.wanted_comic_id IS NOT NULL
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
    SELECT NEW.added_at, 'grabbed', 'books', t.key, t.title, NEW.id, NEW.title, NEW.source
    FROM book_event_titles t
    WHERE (t.kind = 'book' AND t.wanted_id = NEW.wanted_book_id)
       OR (t.kind = 'comic' AND t.wanted_id = NEW.wanted_comic_id);
END;

CREATE TRIGGER book_events_imported_or_failed AFTER UPDATE OF state ON downloads
WHEN NEW.state IN ('imported', 'failed') AND NEW.state IS NOT OLD.state
     AND (NEW.wanted_book_id IS NOT NULL OR NEW.wanted_comic_id IS NOT NULL)
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
    SELECT NEW.updated_at, NEW.state, 'books', t.key, t.title, NEW.id, NEW.title, NEW.message
    FROM book_event_titles t
    WHERE (t.kind = 'book' AND t.wanted_id = NEW.wanted_book_id)
       OR (t.kind = 'comic' AND t.wanted_id = NEW.wanted_comic_id);
END;

CREATE TRIGGER book_events_removed_from_deluge AFTER UPDATE OF deluge_removed ON downloads
WHEN NEW.deluge_removed IN ('kept_data', 'with_data') AND OLD.deluge_removed IS NULL
     AND (NEW.wanted_book_id IS NOT NULL OR NEW.wanted_comic_id IS NOT NULL)
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
    SELECT NEW.deluge_removed_at, 'removed_from_deluge', 'books', t.key, t.title, NEW.id,
           NEW.title,
           CASE NEW.deluge_removed
               WHEN 'with_data' THEN 'removed from Deluge with its data'
               ELSE 'removed from Deluge; its data stays on the download server' END
    FROM book_event_titles t
    WHERE (t.kind = 'book' AND t.wanted_id = NEW.wanted_book_id)
       OR (t.kind = 'comic' AND t.wanted_id = NEW.wanted_comic_id);
END;

-- A file an admin set aside as the wrong book, or one an upgrade replaced, in the trash now.
CREATE TRIGGER book_events_trashed AFTER INSERT ON trashed_files
WHEN NEW.reason IN ('upgrade', 'wrong')
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
    SELECT NEW.trashed_at, iif(NEW.reason = 'wrong', 'set_aside', 'upgraded'), 'books', t.key,
           t.title, d.id, NEW.rel_path,
           iif(NEW.reason = 'wrong', 'set aside as the wrong file, from ' || d.title,
               'replaced by ' || NEW.replaced_by)
    FROM downloads d JOIN book_event_titles t
        ON (t.kind = 'book' AND t.wanted_id = d.wanted_book_id)
        OR (t.kind = 'comic' AND t.wanted_id = d.wanted_comic_id)
    WHERE d.id = NEW.download_id;
END;

-- A release blocklisted: the book it was for, found among downloads first, then search results.
CREATE TRIGGER book_events_blocklisted AFTER INSERT ON blocklist
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, download_id, release)
    SELECT NEW.added_at, 'blocklisted', 'books', t.key, t.title, x.download_id, NEW.title
    FROM (SELECT * FROM (
              SELECT 0 AS rank, d.id AS download_id, d.wanted_book_id, d.wanted_comic_id
              FROM downloads d
              WHERE lower(d.title) = lower(NEW.title) OR d.infohash = NEW.infohash
              UNION ALL
              SELECT 1, NULL, s.wanted_book_id, s.wanted_comic_id
              FROM release_decisions r JOIN searches s ON s.id = r.search_id
              WHERE lower(r.title) = lower(NEW.title))
          ORDER BY rank LIMIT 1) x
    JOIN book_event_titles t
        ON (t.kind = 'book' AND t.wanted_id = x.wanted_book_id)
        OR (t.kind = 'comic' AND t.wanted_id = x.wanted_comic_id);
END;

CREATE TRIGGER book_events_book_taken_off BEFORE DELETE ON wanted_books
BEGIN
    INSERT INTO title_events (at, kind, service, key, title)
    SELECT CAST(strftime('%s', 'now') AS INTEGER), 'taken_off', 'books', t.key, t.title
    FROM book_event_titles t WHERE t.kind = 'book' AND t.wanted_id = OLD.id;
END;
CREATE TRIGGER book_events_comic_taken_off BEFORE DELETE ON wanted_comics
BEGIN
    INSERT INTO title_events (at, kind, service, key, title)
    SELECT CAST(strftime('%s', 'now') AS INTEGER), 'taken_off', 'books', t.key, t.title
    FROM book_event_titles t WHERE t.kind = 'comic' AND t.wanted_id = OLD.id;
END;

-- What was recorded before there was a history for them: the searches and downloads still kept.
INSERT INTO title_events (at, kind, service, key, title, search_id, message)
SELECT s.searched_at, 'searched', 'books', t.key, t.title, s.id,
       ((SELECT coalesce(sum(json_extract(i.value, '$.results')), 0)
         FROM json_each(s.indexers) i)
        + coalesce(json_extract(s.soulseek, '$.results'), 0)) || ' results'
FROM searches s JOIN book_event_titles t
    ON (t.kind = 'book' AND t.wanted_id = s.wanted_book_id)
    OR (t.kind = 'comic' AND t.wanted_id = s.wanted_comic_id)
WHERE s.rss_sync_id IS NULL ORDER BY s.searched_at, s.id;
INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
SELECT d.added_at, 'grabbed', 'books', t.key, t.title, d.id, d.title, d.source
FROM downloads d JOIN book_event_titles t
    ON (t.kind = 'book' AND t.wanted_id = d.wanted_book_id)
    OR (t.kind = 'comic' AND t.wanted_id = d.wanted_comic_id)
ORDER BY d.added_at, d.id;
INSERT INTO title_events (at, kind, service, key, title, download_id, release, message)
SELECT d.updated_at, d.state, 'books', t.key, t.title, d.id, d.title, d.message
FROM downloads d JOIN book_event_titles t
    ON (t.kind = 'book' AND t.wanted_id = d.wanted_book_id)
    OR (t.kind = 'comic' AND t.wanted_id = d.wanted_comic_id)
WHERE d.state IN ('imported', 'failed') ORDER BY d.updated_at, d.id;
