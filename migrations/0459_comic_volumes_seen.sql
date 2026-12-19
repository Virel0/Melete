-- Following a comic series' new volumes without MangaUpdates.
--
-- The last whole volume release names found for a wanted comic have shown, counted only from
-- names that are the series' exactly and in the language wanted; NULL until one is seen. It
-- stands for how many volumes the series has while MangaUpdates doesn't say.
ALTER TABLE wanted_comics ADD COLUMN volumes_seen INTEGER
    CHECK (volumes_seen IS NULL OR volumes_seen >= 0);
