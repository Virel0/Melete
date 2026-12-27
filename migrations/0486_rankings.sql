-- Each person's own order of the titles they've ranked, best first, in five lists. The order is
-- what's kept: scores and tiers are worked out from it. Keyed by Melete's own title ids, as
-- favourites are, so a place outlives the title's files; scans never delete title rows.
CREATE TABLE rankings (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The list it was ranked in. A title that counts under another since stays until it's
    -- ranked again.
    list TEXT NOT NULL CHECK (list IN ('anime', 'movies', 'shows', 'books', 'albums')),
    movie_id INTEGER REFERENCES movies (id),
    series_id INTEGER REFERENCES series (id),
    book_id INTEGER REFERENCES book_works (id),
    book_series_id INTEGER REFERENCES book_series (id),
    album_id INTEGER REFERENCES music_albums (id),
    -- What was said of it first; everything liked comes before everything fine.
    feeling TEXT NOT NULL CHECK (feeling IN ('liked', 'fine', 'disliked')),
    -- Its order among those with the same feeling, lowest first, gaps allowed. Below zero only
    -- while places move along.
    place INTEGER NOT NULL CHECK (place <> 0),
    ranked_at INTEGER NOT NULL,
    CHECK ((movie_id IS NOT NULL) + (series_id IS NOT NULL) + (book_id IS NOT NULL)
         + (book_series_id IS NOT NULL) + (album_id IS NOT NULL) = 1),
    CHECK (CASE list
        WHEN 'anime' THEN movie_id IS NOT NULL OR series_id IS NOT NULL
        WHEN 'movies' THEN movie_id IS NOT NULL
        WHEN 'shows' THEN series_id IS NOT NULL
        WHEN 'books' THEN book_id IS NOT NULL OR book_series_id IS NOT NULL
        ELSE album_id IS NOT NULL END),
    UNIQUE (user_id, movie_id),
    UNIQUE (user_id, series_id),
    UNIQUE (user_id, book_id),
    UNIQUE (user_id, book_series_id),
    UNIQUE (user_id, album_id),
    UNIQUE (user_id, list, feeling, place)
) STRICT;
