### Added

- With Melete's folder on the download server set and SFTP set up, Melete looks through the
  folder each hour for files and folders no torrent in Deluge holds (any torrent, Melete's or
  not) and no download of Melete's may still read (one kept on the download server after its
  torrent was removed, say). Admin health lists them under System (`download_server_files`), the first few by name
  with the day each goes, and each is removed over SFTP once nothing in it has changed for 7
  days and it has been listed for a day. Links are removed as themselves, never followed;
  nothing outside the folder is touched, and without a folder of Melete's own nothing is.
