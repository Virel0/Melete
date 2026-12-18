### Changed

- When full subtitles are wanted and the file has none a person or release made in any of the
  viewer's subtitle languages, playing now picks a subtitle the local AI already translated
  into one of them, with `subtitle_reason` `machine_translation`, so apps can say it's
  machine-translated. Subtitles beside the file, inside it or fetched for it in that language
  always win, and a choice made in the series or subtitles turned off still decide. Playing
  never asks for a translation to be made.
