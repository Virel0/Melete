-- Each movie's and series' vector from the local text encoder, for search by description,
-- titles like one and picks. Keyed by the TMDB entry the library's folders are matched to, so
-- several folders of one film share a vector. `model` names the encoder and its version
-- (`text-encoder-1`), `digest` is the SHA-256 of the text it read, so a changed premise or a new
-- model is embedded again; `vector` is its little-endian 32-bit floats.
CREATE TABLE tmdb_movie_vectors (
    tmdb_id INTEGER PRIMARY KEY REFERENCES tmdb_movies (tmdb_id) ON DELETE CASCADE,
    model TEXT NOT NULL CHECK (length(model) > 0),
    digest BLOB NOT NULL CHECK (length(digest) = 32),
    vector BLOB NOT NULL CHECK (length(vector) > 0 AND length(vector) % 4 = 0),
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE tmdb_series_vectors (
    tmdb_id INTEGER PRIMARY KEY REFERENCES tmdb_series (tmdb_id) ON DELETE CASCADE,
    model TEXT NOT NULL CHECK (length(model) > 0),
    digest BLOB NOT NULL CHECK (length(digest) = 32),
    vector BLOB NOT NULL CHECK (length(vector) > 0 AND length(vector) % 4 = 0),
    made_at INTEGER NOT NULL
) STRICT;
