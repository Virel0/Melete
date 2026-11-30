-- Collections an admin puts together: one made in Melete has a name and holds films and series
-- ("Wizarding World"); one tied to TMDB's collection of films takes its name and films from
-- TMDB, and holds the series added to it (a series and the films made from it). Neither ever
-- removes a title from the library.
CREATE TABLE collections (
    id INTEGER PRIMARY KEY,
    -- A collection made in Melete has a name; one tied to TMDB's has TMDB's.
    name TEXT CHECK (length(name) BETWEEN 1 AND 80),
    tmdb_collection_id INTEGER UNIQUE REFERENCES tmdb_collections (id) ON DELETE CASCADE,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK ((name IS NULL) <> (tmdb_collection_id IS NULL))
) STRICT;

-- The films and series in a collection, by their ids in the library. A collection tied to
-- TMDB's holds series only: its films are TMDB's.
CREATE TABLE collection_titles (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    movie_id INTEGER REFERENCES movies (id) ON DELETE CASCADE,
    series_id INTEGER REFERENCES series (id) ON DELETE CASCADE,
    -- Unix milliseconds.
    added_at INTEGER NOT NULL,
    CHECK ((movie_id IS NULL) <> (series_id IS NULL))
) STRICT;
CREATE UNIQUE INDEX collection_titles_movie ON collection_titles (collection_id, movie_id)
    WHERE movie_id IS NOT NULL;
CREATE UNIQUE INDEX collection_titles_series ON collection_titles (collection_id, series_id)
    WHERE series_id IS NOT NULL;
CREATE INDEX collection_titles_of_movie ON collection_titles (movie_id) WHERE movie_id IS NOT NULL;
CREATE INDEX collection_titles_of_series ON collection_titles (series_id)
    WHERE series_id IS NOT NULL;
