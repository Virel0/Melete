### Added

- Subtitles where there are none, made on the server (Features → Local AI, off by default):
  with the local AI on and a model chosen, videos with an audio track and no subtitles inside
  them, beside them or fetched get subtitles in the language spoken, from their speech. Voice
  activity finds where people speak and only that is read by speech to text, the small model
  (quick, good in English only) or the large one (slow on a CPU, good in many languages), one
  video at a time in the background, never while a video is transcoded. They're kept as WebVTT
  in the data folder (`subtitles/machine/`), never in the library, made again when a file
  changes, and removed when it goes. Nothing leaves the server. They aren't listed to players
  yet.
