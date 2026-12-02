-- Each user's "Skip filler" switch, per series: a row while it's on, none while it's off (as it
-- starts). Next Up and the player's next episode then pass over the series' episodes its filler
-- data marks as filler; nothing else changes for them, and for other users nothing at all.
CREATE TABLE filler_skips (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    series_id INTEGER NOT NULL REFERENCES series (id) ON DELETE CASCADE,
    -- Unix seconds.
    turned_on_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, series_id)
) STRICT;
