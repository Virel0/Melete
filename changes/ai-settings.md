### Added

- An AI page under System's settings puts every AI setting in one place: first what each AI
  feature uses now (the local AI, OpenRouter or neither) and what leaves the server for it,
  then the local AI's settings and state, then OpenRouter's, with Turn off and Turn on
  buttons. `GET /api/v1/admin/local-ai` gives the same list as `features`. The
  settings keep their names and meanings, so `.env` files and saved settings work as before.
- OpenRouter has a switch of its own, `MELETE_OPENROUTER` (on or off). Turned off, nothing is
  sent to OpenRouter and the features it answered stop unless the local AI answers them,
  while its key stays stored, so turning it on again needs nothing re-entered. A setup with only a key stays on.

### Changed

- Local AI and OpenRouter are set up on the AI page: their lines on Features and Outside
  services link there. "AI features (OpenRouter)" is now called OpenRouter.
