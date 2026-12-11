### Added

- Seeding per indexer, under Manage → Indexers: a public tracker's torrents are removed from
  Deluge as soon as everything they brought is in the library, and a private tracker's once
  they've seeded to its share ratio or hours, whichever comes first. An indexer not set follows
  the general setting for imported torrents, as every one did before, and that setting still
  says whether a torrent's files go too. `GET /api/v1/indexers/seeding` lists each indexer's
  and `PUT /api/v1/indexers/{id}/seeding` sets one; Prowlarr imports keep it. Each torrent
  grabbed now records its indexer; ones grabbed before count as from the one indexer whose
  results had their title, when only one did. Making room on the download server keeps to
  the same seeding.
