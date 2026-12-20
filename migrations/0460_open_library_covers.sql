-- Covers for wanted books, from Open Library.
--
-- A work found on Open Library keeps its cover id, when it has a cover, so a wanted book asked
-- for by that work can show its cover: fetched once by that id and kept on the server.
ALTER TABLE open_library_works ADD COLUMN cover_id INTEGER
    CHECK (cover_id IS NULL OR cover_id > 0);
