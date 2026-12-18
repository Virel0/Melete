### Added

- `GET /api/v1/ai` gains `features`: for finding movies and series by description, music by a
  sentence, mixes from a mood, "Featured for you" and titles like one, music by its sound,
  subtitle translation (with the language pairs it can do now) and subtitles from speech,
  whether each can be asked for now and which engine answers it, `local` or `openrouter`. A
  feature is said to be on only when it will answer, so apps can show each one only where it
  works. `enabled` and `sound_search` keep their meaning.
