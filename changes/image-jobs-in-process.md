### Changed

- A backdrop's focus, a title's own poster and backdrop, album covers' colours, and album
  covers and artists' portraits at the sizes apps ask for, are worked out by Melete itself
  instead of ffmpeg: no process is started for them, and they keep working without ffmpeg.
  Images are read under limits set before decoding (no side over 16,384 pixels, no more than
  256 MiB for the pixels), two at a time, on threads of their own. JPEGs are made at quality 86
  with full colour resolution (4:4:4): for a photo within about a dB of ffmpeg's `-q:v 3`, at
  1.2 to 1.6 times the bytes. An image with an EXIF orientation is turned upright.
