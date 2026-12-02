-- A party's own "Skip filler" switch, off as a party starts and set only by whoever made it.
-- While it's on, the party's "next up" passes over episodes the series' filler data marks as
-- filler; each member's own switch plays no part in the party.
ALTER TABLE parties ADD COLUMN skip_filler INTEGER NOT NULL DEFAULT 0
    CHECK (skip_filler IN (0, 1));
