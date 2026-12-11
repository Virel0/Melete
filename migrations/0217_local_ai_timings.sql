-- How long the local AI took on this server for each task, as last measured, for the Local AI
-- page: `items` done in `millis` milliseconds altogether, by the model named. A title read is
-- one title's vector made in the background (measured over a batch); a search is one
-- description turned into a vector.
CREATE TABLE local_ai_timings (
    model TEXT NOT NULL CHECK (length(model) > 0),
    task TEXT NOT NULL CHECK (task IN ('title', 'search')),
    items INTEGER NOT NULL CHECK (items > 0),
    millis INTEGER NOT NULL CHECK (millis >= 0),
    measured_at INTEGER NOT NULL,
    PRIMARY KEY (model, task)
) STRICT;
