### Added

- Opening a lasting watch party starts a session where its own history picks up:
  `POST /api/v1/parties/{id}/session` (only who made it), `POST .../session/join` for those in
  it, and `DELETE .../session` to close it. What its members watch in the session moves the
  party's history on as well as their own; watching alone moves only their own. A party's
  answer says whether it's open, and a watch party says which party it's a session of.
