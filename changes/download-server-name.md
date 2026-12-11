### Changed

- The seedbox is called the download server wherever it's read: the web UI, settings, messages,
  the API's descriptions and the docs. Setting names (`MELETE_SEEDBOX_*`), the
  `melete seedbox host-key` command, and every API path, field and code (`/api/v1/seedbox/test`,
  `seedbox_not_post_quantum`) stay as they were, so existing setups and apps keep working.
