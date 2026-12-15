### Added

- Melete's image with the local AI: each release also publishes `<version>-ai`, the same
  program built with the local AI, so Features → Local AI can run its models. Add
  `compose.ai.yaml` to `COMPOSE_FILE` in `.env` to run it in place of the plain image
  (`MELETE_AI_IMAGE` names another, and the release notes give its digest). The models aren't
  in the image: their files go in `models/` in the config folder, placed by hand until the
  project publishes them. The plain image is unchanged.
