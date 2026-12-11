-- Whether Melete gave a torrent it added to Deluge its label: 'set' once Deluge took it,
-- 'absent' when Deluge no longer had the torrent to label. NULL until tried. Torrents Melete
-- didn't add (in Deluge before it grabbed them) are never labelled, so the label only ever
-- marks Melete's own.
ALTER TABLE downloads ADD COLUMN labelled TEXT
    CHECK (labelled IS NULL OR labelled IN ('set', 'absent'));
