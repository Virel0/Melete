### Added

- Every torrent Melete adds to Deluge gets the label "melete": Melete turns Deluge's Label
  plugin on and makes the label, and torrents it added before get the label too. Torrents that
  were in Deluge before Melete grabbed them never do. With Melete's folder set
  (`MELETE_DELUGE_FOLDER`, with Deluge's settings), new torrents download into it and the label
  moves finished ones there; the folder must be inside the one the download server's SFTP
  copies from.

### Fixed

- A torrent Deluge is still moving to its finished folder is no longer taken as finished, so
  its copy home starts from where its files end up rather than where they were.
