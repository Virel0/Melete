### Fixed

- Files named from the first episode now follow the episode order a series follows, so a long
  series switched to a one-season episode group no longer shows most of its files outside that
  season. That covers names that also give a season and episode in another order ("Show -
  S06E05 - 120 - Title"), and names whose episode is numbered from the first in seasons split
  another way ("Show - S21E481"): one that's no episode of the order, in a season whose names
  carry on from the earlier seasons', is counted by its episode number, under TMDB's own order
  too. The episode order picker's "holds N of the files' episodes" counts those files as a
  switch would number them. On Manage, a season the chosen order doesn't have says its files
  are on disk but not in this episode order, rather than looking complete.
