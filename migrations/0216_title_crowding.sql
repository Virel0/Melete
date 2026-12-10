-- How crowded the library is around each title, for picks by taste (`helicon_models::taste`):
-- the title's mean closeness to the library's titles, from the same encoder's vectors. NULL
-- until it's worked out, and again when the title's vector is made afresh; worked out for
-- every title whenever one is NULL, as a title added changes everyone's.
ALTER TABLE tmdb_movie_vectors ADD COLUMN crowding REAL CHECK (crowding IS NULL OR crowding > 0);
ALTER TABLE tmdb_series_vectors ADD COLUMN crowding REAL CHECK (crowding IS NULL OR crowding > 0);

-- Raised by every change to the title vectors, so the server knows when the copy of them it
-- holds in memory for picks is stale; `token` tells one database from another.
CREATE TABLE title_vectors_version (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    token BLOB NOT NULL CHECK (length(token) = 16),
    version INTEGER NOT NULL CHECK (version >= 0)
) STRICT;

INSERT INTO title_vectors_version (id, token, version) VALUES (1, randomblob(16), 0);

CREATE TRIGGER tmdb_movie_vectors_added AFTER INSERT ON tmdb_movie_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;

CREATE TRIGGER tmdb_movie_vectors_changed AFTER UPDATE ON tmdb_movie_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;

CREATE TRIGGER tmdb_movie_vectors_removed AFTER DELETE ON tmdb_movie_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;

CREATE TRIGGER tmdb_series_vectors_added AFTER INSERT ON tmdb_series_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;

CREATE TRIGGER tmdb_series_vectors_changed AFTER UPDATE ON tmdb_series_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;

CREATE TRIGGER tmdb_series_vectors_removed AFTER DELETE ON tmdb_series_vectors
BEGIN
    UPDATE title_vectors_version SET version = version + 1;
END;
