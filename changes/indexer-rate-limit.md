### Changed

- An indexer that answers "too many requests" (HTTP 429) is left alone by RSS syncs and
  searches for as long as it asks (`Retry-After`), or 10 minutes, instead of being asked again
  at once. The admin page shows it as a note, and as a problem only when it happens in 3 RSS
  syncs running.
