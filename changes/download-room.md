### Added

- Melete watches the room on the download server once a level is set
  (`MELETE_DELUGE_MIN_FREE_GB`, with Deluge's settings): Deluge's free space on the disk
  Melete downloads to, checked each minute. Below the level, admins are alerted once (and
  again when there's room), admin health shows `download_server_low` under System, new
  torrent grabs wait (`409`), and Melete removes its own torrents already in the library from
  Deluge, with their data, oldest first, until enough is freed. A torrent short of the share
  ratio or time set for seeding stays.
