-- A guest link's address names its invite by a lookup, a hash of its secret that lets no one in
-- (the secret stays after `#`, which browsers never send), so the server can answer a link that
-- no longer opens with nothing at all. Links made before this have none.
ALTER TABLE watch_party_invites ADD COLUMN lookup TEXT
    CHECK (lookup IS NULL OR length(lookup) = 32);
CREATE UNIQUE INDEX watch_party_invites_lookup ON watch_party_invites (lookup);
