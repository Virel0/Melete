-- What TMDB calls the parts of an episode group ("Alabasta" in an order by story arcs), by the
-- season each is read as. A part called what its number already says ("Season 2") has no row.
CREATE TABLE tmdb_episode_group_seasons (
    group_id TEXT NOT NULL REFERENCES tmdb_episode_groups (id) ON DELETE CASCADE,
    season INTEGER NOT NULL CHECK (season >= 0),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    PRIMARY KEY (group_id, season)
) STRICT;

-- Groups fetched before have no names yet: ask for them again.
UPDATE tmdb_series SET episode_groups_fetched_at = NULL;
