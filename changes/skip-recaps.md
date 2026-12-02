### Added

- Recaps found by listening: while intro detection is on, the stretch before each episode's
  intro and a short one after it (the first few minutes when it has none) are compared with
  the two episodes before it, and clips of them close together are its recap. A chapter
  named as a recap ("Recap", "Previously", "Summary", "Recap - Episode 3" and the like) still
  comes first, and nothing is listened for in that file. Apps get the recap where they get the
  intro and credits, with `source: "audio"` or `"chapter"`; it never overlaps the intro.
- "Recaps" in Your account's playback settings: Off, Manual (a Skip recap button while one
  plays) or Automatic (skipped by itself, once a play), each viewer's own and Off by default.
  A recap that runs straight into the intro is one skip: "Skip recap and intro", or, with
  intros skipped by themselves too, one jump to the intro's end, stopping at the intro's start
  when that opening is new to the viewer. Read and set with `GET` and
  `PUT /api/v1/me/playback/recaps`.

### Changed

- Skipping parts by themselves (`auto_skip`) now covers intros and previews; recaps follow the
  new Recaps setting. Whoever had it on has Recaps set to Automatic. A chapter-named recap no
  longer shows Skip recap to someone whose Recaps setting is Off.
