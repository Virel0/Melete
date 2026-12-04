-- Aoide's records name a track `trackId` and a playlist's source `sourcePlaylistId` (`track_id`
-- and `source_playlist_id` when snake_case); older ones carry the names of the server Aoide
-- started on. Rename them in the records already stored, at every depth (`fieldUpdatedAt` names
-- the fields it dates), every other byte as it was; push renames from here on (wire_names.rs).
--
-- A name followed by a colon outside a string is a field name: in a JSON string a quote is
-- escaped, so `"jellyfinId":` is never part of a value. Every Aoide app and Melete writes
-- records compactly, without a space before the colon. A record that holds the current name
-- already is left alone rather than given the name twice.
UPDATE aoide_ops SET payload = replace(payload, '"jellyfinId":', '"trackId":')
WHERE instr(payload, '"jellyfinId":') > 0 AND instr(payload, '"trackId":') = 0;

UPDATE aoide_ops SET payload = replace(payload, '"sourceJellyfinId":', '"sourcePlaylistId":')
WHERE instr(payload, '"sourceJellyfinId":') > 0 AND instr(payload, '"sourcePlaylistId":') = 0;

UPDATE aoide_ops SET payload = replace(payload, '"jellyfin_id":', '"track_id":')
WHERE instr(payload, '"jellyfin_id":') > 0 AND instr(payload, '"track_id":') = 0;

UPDATE aoide_ops SET payload = replace(payload, '"source_jellyfin_id":', '"source_playlist_id":')
WHERE instr(payload, '"source_jellyfin_id":') > 0 AND instr(payload, '"source_playlist_id":') = 0;
