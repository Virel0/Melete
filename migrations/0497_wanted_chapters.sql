-- Wanting a comic's chapters before a volume collects them, chosen series by series.
--
-- From which chapter on; NULL wants none, as before.
ALTER TABLE wanted_comics ADD COLUMN chapters_from REAL
    CHECK (chapters_from IS NULL OR chapters_from >= 0);
-- Whether a chapter Melete downloaded goes to its library's trash once a volume here holds it.
ALTER TABLE wanted_comics ADD COLUMN trash_collected INTEGER NOT NULL DEFAULT 0
    CHECK (trash_collected IN (0, 1));
-- The last whole chapter release names found for it have shown, counted as volumes_seen is.
ALTER TABLE wanted_comics ADD COLUMN chapters_seen INTEGER
    CHECK (chapters_seen IS NULL OR chapters_seen >= 0);
