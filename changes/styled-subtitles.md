### Added

- Styled subtitles for anime episodes that have none (Settings → Outside services, "Styled
  subtitles feed", off until an admin enters an address): on a series' Manage page, "Find styled
  subtitles" per episode or for the whole series fetches only the styled (ASS) subtitles and
  their fonts from an AnimeTosho-style feed, never the video. Nothing runs on a schedule. A track
  is kept only when its release and file are named for the episode and its timing fits the
  video: checked against the episode's own plain subtitles, else the speech the local AI hears,
  moved to fit (up to three pieces for a different intro or cut) and refused when it doesn't fit
  clearly, or no better than chance would. Kept in Melete's data folder, never in the library, listed with the file's subtitles
  as fetched (where from, which release) with its fonts, and removable. Only the series' title
  and the episode's number are searched for. Not yet checked against a live feed.
