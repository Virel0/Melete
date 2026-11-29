### Added

- Auto quality, the new default in the player and for watch party guests: the video's quality
  fits how fast it actually arrives. The player measures the start of the file for a moment
  before playing, and each converted segment as it comes, and plays the file as it is when it
  fits with room to spare, else holds it to the highest quality that does. A stall lowers it at
  once to what the connection keeps up with, and says so; it goes back up at the next video.
  The speed is measured rather than guessed from the kind of connection, which most browsers
  don't say. In a watch party each device's quality is its own, so a slow phone lowers its own
  stream rather than holding everyone. A quality chosen by hand stays as chosen, and Original
  is still there. A lower quality is a conversion on the server, so several slow devices on
  Auto use more of its conversions than playing the file as it is.
