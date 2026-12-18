### Fixed

- A file whose name gives the title of another episode than its season and episode make it
  (a show kept in several numberings, "S02E36 - <the 36th's title>" under an order whose S02E36
  is the 88th) is counted as the episode its title names, or as none when the order followed
  leaves that one out, rather than listed and played as the episode its numbers say. Underscores
  for spaces no longer hide a name's title. Files counted wrongly before are put right when the
  server starts, and meanwhile such a file is never offered to play: not in an episode's
  file list, next up (a member's or a watch party's), continue watching or a preview clip.
