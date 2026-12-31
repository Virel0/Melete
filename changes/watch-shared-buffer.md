### Changed

- When a video in Downloads keeps receiving less than it plays, the player
  can build a larger buffer at the first stall. This can mean a longer wait
  then and fewer interruptions while sharing a slow connection.
