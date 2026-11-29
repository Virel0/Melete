-- Each time a lasting party is open is a session: a row of `watch_parties` that names its party.
-- A session from the player's own Watch together, with no lasting party, names none, as before.
-- A party has one session at a time; it ends as any watch party does (everyone gone, an idle
-- day, or ended by whoever opened it), taking its guests and their links with it.
ALTER TABLE watch_parties ADD COLUMN party_id INTEGER REFERENCES parties (id) ON DELETE CASCADE;
CREATE UNIQUE INDEX watch_parties_party ON watch_parties (party_id) WHERE party_id IS NOT NULL;
