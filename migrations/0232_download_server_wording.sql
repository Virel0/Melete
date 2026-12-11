-- The machine Deluge runs on is called the download server in everything a person reads. The
-- title event written when an imported torrent is removed from Deluge keeping its data said
-- "seedbox": the trigger is made again with the new wording, and what's stored already is
-- reworded the same way, along with download and title-event messages written before the
-- rename.
DROP TRIGGER title_events_removed_from_deluge;
CREATE TRIGGER title_events_removed_from_deluge AFTER UPDATE OF deluge_removed ON downloads
WHEN NEW.deluge_removed IN ('kept_data', 'with_data') AND OLD.deluge_removed IS NULL
BEGIN
    INSERT INTO title_events (at, kind, service, key, title, season, episode, download_id, release,
                              message)
    SELECT NEW.deluge_removed_at, 'removed_from_deluge', t.service, t.key, t.title, NEW.season,
           NEW.episode, NEW.id, NEW.title,
           CASE NEW.deluge_removed
               WHEN 'with_data' THEN 'removed from Deluge with its data'
               ELSE 'removed from Deluge; its data stays on the download server' END
    FROM title_event_titles t
    WHERE (t.kind = 'movie' AND t.wanted_id = NEW.wanted_movie_id)
       OR (t.kind = 'series' AND t.wanted_id = NEW.wanted_series_id)
       OR (t.kind = 'album' AND t.wanted_id = NEW.wanted_album_id)
       OR (t.kind = 'song' AND t.wanted_id = NEW.wanted_song_id);
END;

UPDATE title_events
SET message = replace(replace(message, 'the seedbox', 'the download server'),
                      'The seedbox', 'The download server')
WHERE message GLOB '*[Tt]he seedbox*';
UPDATE downloads
SET message = replace(replace(message, 'the seedbox', 'the download server'),
                      'The seedbox', 'The download server')
WHERE message GLOB '*[Tt]he seedbox*';
