-- A show's own audio choice: the language its episodes should have, used over its profile's,
-- and the lowest resolution a release in that language may have to replace a file without it
-- (NULL: one step below the file's own).
ALTER TABLE wanted_series ADD COLUMN audio_language TEXT
    CHECK (audio_language IS NULL OR length(audio_language) BETWEEN 2 AND 8);
ALTER TABLE wanted_series ADD COLUMN lowest_resolution INTEGER
    CHECK (lowest_resolution IS NULL OR lowest_resolution IN (480, 576, 720, 1080, 2160));
-- When an imported download for a show with its own audio choice was checked for that audio
-- (its files probed); NULL until then.
ALTER TABLE downloads ADD COLUMN audio_checked_at INTEGER;
