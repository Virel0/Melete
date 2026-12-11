-- What's in Melete's own folder on the download server that no torrent in Deluge holds, at
-- the latest look: each by its name in the folder, with when anything in it last changed and
-- since when it has been listed. One goes once unchanged for a week and listed for a day; the
-- list is replaced at each look, keeping when each was first listed.
CREATE TABLE download_server_files (
    name TEXT PRIMARY KEY
        CHECK (name <> '' AND name NOT IN ('.', '..') AND instr(name, '/') = 0),
    changed_at INTEGER NOT NULL,
    listed_at INTEGER NOT NULL
) STRICT;
