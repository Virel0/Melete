### Added

- With `MELETE_LOCAL_AI_ON_DEVICE` on (off by default), the apps may keep the text encoder and
  the mix-rules model on a device, so mixes from a mood and music by a sentence answer there
  without a connection: `GET /api/v1/ai/device` lists what a device may keep, with each file's
  size and SHA-256, and `GET /api/v1/ai/device/files/{name}` serves those files, checked before
  they're sent, with byte ranges to resume and the SHA-256 as ETag, two at once per person;
  both open through ways in that open music.
  `GET /api/v1/ai` says per feature whether a device may answer it (`device`), and the event
  stream sends `ai_device_changed` when that changes.
