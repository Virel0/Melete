-- Per-device reading keys: an e-reader signs in with its person's user name and one of these,
-- never their password, for KOReader's progress sync and OPDS catalogues, and reaches nothing
-- else. Only a hash is kept: SHA-256 of the key's MD5 as lowercase hex, since KOReader sends
-- that MD5 and an OPDS reader the key itself. Revoking deletes the row.
CREATE TABLE reading_keys (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    key_hash BLOB NOT NULL UNIQUE CHECK (length(key_hash) = 32),
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
) STRICT;
CREATE INDEX reading_keys_by_user ON reading_keys (user_id);
