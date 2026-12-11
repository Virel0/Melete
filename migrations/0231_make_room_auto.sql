-- What Make room's automatic mode did, title by title, so its daily cap can be kept, what it
-- has under way counted, and each action undone: a title moved to the trash (its trashed files
-- linked below), or queued to be swapped for a smaller release or compressed. `saves` is the
-- space the action was expected to free, in bytes; `undone_at` is set once it's undone.
-- `moving` marks a removal whose files were still moving to the trash on a slow share when it
-- was logged (they're recorded there once the move finishes, and put back from the trash page);
-- `monitored` is whether the wanted title was monitored before, so undoing can turn it back on
-- (NULL when it wasn't on the wanted list).
CREATE TABLE make_room_auto_actions (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('movie', 'series')),
    title_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('delete', 'swap', 'compress')),
    saves INTEGER NOT NULL CHECK (saves >= 0),
    acted_at INTEGER NOT NULL,
    undone_at INTEGER,
    moving INTEGER NOT NULL DEFAULT 0 CHECK (moving IN (0, 1)),
    monitored INTEGER CHECK (monitored IS NULL OR monitored IN (0, 1))
) STRICT;

CREATE INDEX make_room_auto_actions_at ON make_room_auto_actions (acted_at);

-- The files a delete moved to the trash, which undoing it puts back.
CREATE TABLE make_room_auto_trash (
    action_id INTEGER NOT NULL REFERENCES make_room_auto_actions (id) ON DELETE CASCADE,
    trashed_file_id INTEGER NOT NULL REFERENCES trashed_files (id) ON DELETE CASCADE,
    PRIMARY KEY (action_id, trashed_file_id)
) STRICT;
