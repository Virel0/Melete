-- What comparing Pieria's reading of each film and episode with ffprobe's came to, by file
-- version and Pieria's: kept so a file is compared once, and so the totals outlive a restart.
-- Nothing that names a file, a title or a person: only kinds of media and names of fields.
CREATE TABLE pieria_checks (
    file_id INTEGER PRIMARY KEY REFERENCES media_files (id) ON DELETE CASCADE,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    checked_at INTEGER NOT NULL,
    -- What `pieria --version` said.
    pieria TEXT NOT NULL,
    -- unread: ffprobe couldn't read it, so there's nothing to compare with.
    outcome TEXT NOT NULL CHECK (outcome IN ('matched', 'differed', 'refused', 'unread')),
    -- The container and codecs, as ffprobe names them: 'matroska hevc eac3'.
    media TEXT NOT NULL,
    -- The fields that differ ('audio.channel_layout duration_seconds'), or why Pieria gave none.
    found TEXT NOT NULL
) STRICT;
