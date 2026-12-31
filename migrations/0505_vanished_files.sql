-- When a library's scans began to find a good part of its files gone at once, and how many: a disk
-- of a pool is missing, more likely than that someone removed them all. They stay listed for a
-- while before a scan believes it.
ALTER TABLE libraries ADD COLUMN vanished_since INTEGER;
ALTER TABLE libraries ADD COLUMN vanished_files INTEGER;
-- Whether the settings still name it: one taken out of them keeps its row, but its folder is no
-- library's any more.
ALTER TABLE libraries ADD COLUMN configured INTEGER NOT NULL DEFAULT 1 CHECK (configured IN (0, 1));
-- The scan that last kept a file listed though it wasn't there; it still counts as kept while that
-- is also the scan that last saw it.
ALTER TABLE media_files ADD COLUMN kept_generation INTEGER;
