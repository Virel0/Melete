### Added

- Search music by its sound, on the server: with the local AI and search by sound on,
  `POST /api/v1/ai/music/sound-search` turns a description ("slow, sad piano") into a vector
  with the text half of LAION CLAP and answers with the 20 songs the person may see whose sound
  lies nearest, from the vectors the sound encoder keeps for each song. The web app's Ask by
  description shows them as "Sounds like", beside the usual results. `GET /api/v1/ai` says
  whether it answers (`sound_search`). Nothing leaves the server, and it isn't counted against
  the hourly limit.
