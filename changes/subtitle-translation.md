### Added

- Subtitles translated on the server when someone asks (Features → Local AI, off by
  default): anyone who may play a video can ask for one of its text subtitles in another
  language (`POST /api/v1/files/{id}/subtitles/translate`), French, German, Italian, Japanese
  or Spanish into English, and English, German, Italian, Japanese or Spanish into French. It's
  translated line by line in the background with Helicon's OPUS-MT models, one subtitle at a
  time and never while a video is transcoded, kept in the data folder (`subtitles/machine/`),
  never in the library, and listed with the video's subtitles as machine-made, titled
  "Machine-translated". Nothing is translated unless someone asks, and nothing leaves the
  server.
