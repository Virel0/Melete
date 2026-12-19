### Added

- Reading keys: each person makes a key per e-reader on their account page (E-readers), and
  the e-reader signs in with their user name and that key, never their password, over HTTP
  Basic or KOReader's own headers. A key reaches only the reading routes, sees only what its
  person may see, and is revoked on its own; changing the password revokes them all. Wrong
  keys are slowed down as sign-ins are. KOReader can check its key at `/api/v1/koreader`; its
  progress sync follows.
