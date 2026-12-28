-- Whose requests are approved at once, kind by kind. `users.requests_approved` still lets
-- through everything, kinds added later included; these rows are for someone let through for
-- some of them only, so nobody has both.
CREATE TABLE request_approvals (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    service TEXT NOT NULL CHECK (service IN (
        'movies', 'series', 'anime', 'music', 'books', 'audiobooks', 'comics', 'manga')),
    PRIMARY KEY (user_id, service)
) STRICT, WITHOUT ROWID;

-- Why a request that goes straight through wasn't approved all the same, such as two libraries
-- it could go in and none chosen; only while it waits.
ALTER TABLE requests ADD COLUMN waits_because TEXT
    CHECK (waits_because IS NULL OR state = 'requested');
