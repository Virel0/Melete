### Added

- Admins can see what Melete sends outside itself (`GET /api/v1/admin/outgoing` and
  `/api/v1/admin/outgoing/hours`): where each request went, what for, what it asked and how it was
  answered, with anything that could be a key left out. It's kept in memory for a day, never
  written down.
