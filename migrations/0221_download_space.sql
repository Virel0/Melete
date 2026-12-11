-- The room on the download server at the latest check: Deluge's free space on the disk Melete
-- downloads to, and since when it has been under the level an admin set (NULL while it isn't,
-- or while no level is set). One row.
CREATE TABLE download_space (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    free_bytes INTEGER NOT NULL CHECK (free_bytes >= 0),
    level_bytes INTEGER NOT NULL CHECK (level_bytes >= 0),
    checked_at INTEGER NOT NULL,
    low_since INTEGER
);
