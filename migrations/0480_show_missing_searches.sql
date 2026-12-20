-- A run for what's missing or below its cutoff may be for one wanted series alone, started from
-- its own page. It's still the series area's one run at a time.
ALTER TABLE missing_searches ADD COLUMN wanted_series_id INTEGER
    REFERENCES wanted_series (id) ON DELETE SET NULL;
