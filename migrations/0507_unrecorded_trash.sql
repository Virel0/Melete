-- A file found in a library's trash folder that nothing had recorded: Melete stopped between
-- moving it there and writing that down, or someone put it there by hand. Its reason is kept as
-- 'removed', which starts no title's history; this says the reason isn't known.
ALTER TABLE trashed_files
    ADD COLUMN unrecorded INTEGER NOT NULL DEFAULT 0 CHECK (unrecorded IN (0, 1));
