### Added

- A setting with Deluge's, off by default: "Let low room cut seeding short"
  (`MELETE_DELUGE_ROOM_CUTS_SEEDING`). On, when the download server is under the room to keep
  free and Melete's torrents done seeding don't free enough, it also removes its own imported
  torrents still short of the seeding their indexer or the general wait asks, with their data,
  those closest to their goal first.
- A setting with Deluge's: "Trackers not set as public or private"
  (`MELETE_DELUGE_UNKNOWN_TRACKERS`), for torrents from an indexer not set as a public or
  private tracker and from no indexer. "Follow the general seeding settings", the default, is
  what Melete did before: such a torrent waits only for the general ratio or hours, so with
  neither set it can be removed right after import, or to make room. "Wait as for a private
  tracker" keeps it until a share ratio of 1 or two weeks seeding, or the general wait where
  that asks more, both after import and when room is low. Pick it if any of your indexers
  might be a private tracker.
