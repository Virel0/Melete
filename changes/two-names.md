### Fixed

- Releases that give a title twice, such as "Title | Other title - S01E05", are found, in searches
  and in RSS syncs, when both are names of the title. TMDB is asked what the title is also called.
  One with a name that isn't known as the title's is still refused, and says so.
  So is one of season 1 when a name could be a later season's.
- Releases whose indexer escapes their names twice ("Tom &amp;amp; Jerry") are matched to their
  title.
