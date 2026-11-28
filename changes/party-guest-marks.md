### Added

- Watch party guests get what a household player has for the seek bar: the party's file now
  comes with its intro, credits, recap and preview, its chapters, and whether it has seek-bar
  previews (`GET /api/v1/party/file`), and the previews themselves come from
  `GET /api/v1/party/trickplay`, with each sheet from the guest's own stream link. Nothing is
  ever new to a guest, so no player skips an intro for them by itself.
