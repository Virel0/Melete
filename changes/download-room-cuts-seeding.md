### Added

- A setting with Deluge's, off by default: "Let low room cut seeding short"
  (`MELETE_DELUGE_ROOM_CUTS_SEEDING`). On, when the download server is under the room to keep
  free and Melete's torrents done seeding don't free enough, it also removes its own imported
  torrents still short of the seeding their indexer or the general wait asks, with their data,
  those closest to their goal first.
