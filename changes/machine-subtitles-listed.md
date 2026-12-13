### Added

- Subtitles the local AI made from a video's speech are listed with the video's other
  subtitles (`GET /api/v1/files/{id}/subtitles` and a watch party guest's list), titled
  "Machine-made" and marked `machine_made: true`, and served as WebVTT under the stream link
  like the others, so players, the web player among them, can offer them and show they're
  machine-made. Only those made for the file as it is now are listed.
