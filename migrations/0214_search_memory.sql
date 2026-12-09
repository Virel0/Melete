-- Search memory: each person's searches by description and what they then opened and played
-- from them, so the titles they chose move up the next time they search the same way. Kept on
-- the server only; a person's own, never shown to anyone else.
CREATE TABLE search_memory (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('movie', 'series')),
    -- The words searched, as compared: lower case, accents and punctuation aside.
    phrase TEXT NOT NULL CHECK (phrase != ''),
    searched_at INTEGER NOT NULL
) STRICT;

CREATE INDEX search_memory_phrase ON search_memory (user_id, kind, phrase);
CREATE INDEX search_memory_age ON search_memory (searched_at);

-- Each title a search answered with, where it was shown, and what came of it.
CREATE TABLE search_memory_results (
    search_id INTEGER NOT NULL REFERENCES search_memory (id) ON DELETE CASCADE,
    -- A movie's or a series' id, by the search's kind.
    title_id INTEGER NOT NULL,
    -- Its place in the results as shown, from 0.
    place INTEGER NOT NULL CHECK (place >= 0),
    opened_at INTEGER,
    -- The furthest position played of its files after it was opened, and when last played.
    furthest_seconds REAL CHECK (furthest_seconds >= 0),
    finished INTEGER NOT NULL DEFAULT 0 CHECK (finished IN (0, 1)),
    last_played_at INTEGER,
    CHECK (furthest_seconds IS NULL OR opened_at IS NOT NULL),
    PRIMARY KEY (search_id, title_id)
) STRICT;
