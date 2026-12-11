### Added

- Melete looks each minute for torrents left in Deluge: ones carrying its label that it no
  longer follows (added over an hour ago), and others in error that it doesn't follow. Admin
  health lists how many under System (`download_server_leftovers`, waiting for an admin).
  Melete never removes them; an admin decides in Deluge.
