### Fixed

- A season split into parts ("Season 3 Part 1", "Season 3 pt2.", "S03 Pt. 2", "S3 Pt2",
  "Season 3 Cour 2") is read as that part of the season, not the whole season. A search for the
  season takes it, and after grabbing a part, the same sync grabs the best release of each other
  part it found. It never grabs the same part twice, or a part beside a pack of the whole
  season: when a pack of the whole season ranks first, it's taken alone. "Parts 1-2", "Part
  1+2" and "Part 1 & 2" are the whole season. A part word that can't be read ("Season 3 Part
  Five") leaves the season unread, so it's never taken for the whole season.
- A part of a season is grabbed for its own episodes: as new when nothing of the season is here
  or only its other parts are on their way, and for the season's missing episodes when files
  of it are on disk, replacing none of them. The same part brought in before is upgraded only
  for the episodes that download brought.
- A part after the first whose files are numbered from 01 (or from no higher than how many
  files it holds) stays behind with a message saying why: those numbers may be the part's own,
  so which of the season's episodes they are can't be told. Files numbered past the season's
  start, or counted from the series' first episode into the season, come home as before.
