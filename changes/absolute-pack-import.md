### Added

- Try again on a failed torrent download in Downloads (Manage's queues and the downloads page),
  and `POST /api/v1/downloads/{id}/retry`: a torrent that finished on the seedbox and then
  failed to come home is copied home again from there, without downloading it again. A
  download that failed before this release can be tried again too, such as a batch that
  stopped on "two of its files are named …". One whose release is blocklisted (judged not the
  title, or unsuitable) isn't, nor one never finished, or whose files Deluge deleted or no
  longer has.

### Fixed

- A series batch numbered from the first episode across seasons ("Show (0001-1071+Movies+
  Specials)"), taken for one season, brings home that season's episodes alone, as a pack named
  "S01-S05" does, rather than every file into that season's folder. Its films, and anything in
  a specials folder, stay behind; its other monitored seasons with missing episodes are
  brought home from the seedbox in turn afterwards.
- A pack taken for its season that carries an episode twice (a BD and a CR copy in folders of
  their own) brings home the larger copy and the subtitles beside it, rather than failing on
  the clash of their names.
