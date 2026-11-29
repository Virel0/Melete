-- A guest link lets in as many people as whoever made it chose, 1 to 5, and stops working once
-- used up, past its day, or when its party ends, whichever comes first. A used link stays while
-- its party does, so those in it see who came in through which link.
ALTER TABLE watch_party_invites ADD COLUMN admits INTEGER NOT NULL DEFAULT 1
    CHECK (admits BETWEEN 1 AND 5);
ALTER TABLE watch_party_invites ADD COLUMN admitted INTEGER NOT NULL DEFAULT 0
    CHECK (admitted BETWEEN 0 AND admits);
-- The link each guest came in through; none for one taken back since.
ALTER TABLE watch_party_guests ADD COLUMN invite_id INTEGER
    REFERENCES watch_party_invites (id) ON DELETE SET NULL;
