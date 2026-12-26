-- Titles a person keeps out of their own stats and yearly recap. What they watch or read of
-- them is still kept, so letting one back in brings it all back.
CREATE TABLE stats_left_out (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    movie_id INTEGER REFERENCES movies (id),
    series_id INTEGER REFERENCES series (id),
    book_id INTEGER REFERENCES book_works (id),
    -- Every book in it.
    book_series_id INTEGER REFERENCES book_series (id),
    left_out_at INTEGER NOT NULL,
    CHECK ((movie_id IS NOT NULL) + (series_id IS NOT NULL) + (book_id IS NOT NULL)
         + (book_series_id IS NOT NULL) = 1),
    UNIQUE (user_id, movie_id),
    UNIQUE (user_id, series_id),
    UNIQUE (user_id, book_id),
    UNIQUE (user_id, book_series_id)
) STRICT;
