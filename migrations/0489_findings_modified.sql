-- When a noted file was last changed, in Unix seconds, so one an admin moves to the trash is
-- checked to be the file the report is about. NULL for a folder, and for what was noted before
-- this until the next whole scan.
ALTER TABLE library_findings ADD COLUMN modified_at INTEGER;
