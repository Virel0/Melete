### Changed

- Torrents in Deluge carrying Melete's label that it no longer follows (a download taken off the
  list but left in Deluge, say) are now removed with their data once seeded: as their indexer
  asks when Melete knows which it came from and its seeding is set, as chosen for trackers of
  unknown type when it knows the indexer but not whether it is public or private, otherwise to
  a share ratio of 1 or two weeks seeding, or the general wait where that asks more. Never one without the
  label, and never within an hour of Deluge adding it or Melete finding it. Torrents in error
  that Melete didn't add are still only listed.
