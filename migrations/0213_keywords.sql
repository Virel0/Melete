-- Each title's TMDB keywords (short English phrases for its subjects, settings and themes), as
-- a JSON array of names in TMDB's order, for search by description. NULL until asked for; a
-- title is asked for them once, by the TMDB id already used.
ALTER TABLE tmdb_movies ADD COLUMN keywords TEXT CHECK (keywords IS NULL OR json_valid(keywords));
ALTER TABLE tmdb_series ADD COLUMN keywords TEXT CHECK (keywords IS NULL OR json_valid(keywords));
