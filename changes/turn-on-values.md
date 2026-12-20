### Added

- The Soulseek and VPN (Gluetun) pages under Outside services can make new keys and logins:
  "Make new keys and logins" shows the `.env` lines to paste, Gluetun's whole roles file with
  both keys filled in, and the values for Melete's own settings (filled in on the page, to
  save). They're made fresh each time, shown once and kept nowhere; Melete still writes neither
  slskd's nor Gluetun's files (`POST /api/v1/settings/services/{key}/new-values`).
