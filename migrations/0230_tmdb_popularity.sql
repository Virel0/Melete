-- TMDB's popularity for each title, as its details give it, for Make room: a measure of how
-- much people look at it on TMDB now (views, votes, watchlists and the like lately), unbounded,
-- with the most popular titles in the hundreds. NULL until the title's details are next fetched.
ALTER TABLE tmdb_movies ADD COLUMN popularity REAL CHECK (popularity IS NULL OR popularity >= 0);
ALTER TABLE tmdb_series ADD COLUMN popularity REAL CHECK (popularity IS NULL OR popularity >= 0);
