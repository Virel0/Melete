### Fixed

- Music release names are read more reliably, checked against the names Lidarr tests its own
  reader with. "FLAC24" and "24bit192kHz" count as 24-bit, "[320]" and "192 kbps" with no
  format named as MP3, and a collection's years ("1990-2020") no longer as one album's year.
- Albums and artists whose name is only signs ("?", "+", "÷") can be found.
- "Ænima" and "Aenima", or "Straße" and "Strasse", count as the same title everywhere.
