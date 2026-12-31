-- How long each listen ran, for those from Aoide's apps: they say it as `msPlayed`, which wasn't
-- read, so their listens counted no minutes. Taken from each listen's newest op still in the
-- sync log; one that hadn't ended, or whose ops are gone, stays without.
UPDATE music_plays SET position_ms = CAST(said.ms AS INTEGER)
FROM (
    -- With max(), SQLite takes the other columns from the row that has it.
    SELECT user_id, entity_id, max(seq),
        coalesce(json_extract(payload, '$.msPlayed'), json_extract(payload, '$.ms_played')) AS ms
    FROM aoide_ops WHERE entity = 'play_events' GROUP BY user_id, entity_id
) AS said
WHERE music_plays.user_id = said.user_id AND music_plays.event_id = said.entity_id
  AND music_plays.source = 'sync' AND music_plays.position_ms IS NULL
  AND music_plays.ended_at IS NOT NULL
  AND typeof(said.ms) IN ('integer', 'real') AND said.ms >= 0;
