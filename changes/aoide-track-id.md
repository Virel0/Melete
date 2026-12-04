### Changed

- Aoide's sync records name a track `trackId` (and a playlist's source `sourcePlaylistId`).
  Records already stored are renamed once when Melete starts, and records from apps that
  still use the older names are renamed as they arrive. Update the Aoide apps to a version
  that reads `trackId` before updating Melete: older ones don't understand records after
  this.
