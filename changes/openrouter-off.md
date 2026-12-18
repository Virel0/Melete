### Fixed

- Removing a secret under Settings now turns its service off in the same save, instead of
  being refused because another of its settings needs it. Removing OpenRouter's API key clears
  its model too, so AI features stop and nothing more is sent to OpenRouter. The same goes for
  slskd's API key (its address), Deluge's password (Download torrents), the download server's
  password (its host, user, host key and folders), the sign-in provider's client secret (its
  issuer, client id and callback address), OpenSubtitles' key (its login) and password (the
  username), the deSEC token under the DNS challenge (the domain), the email password (the
  username) and the VPN's key (its control server). Under Remove it, the page says what goes
  with it. Saving says when a service is off, and a service with only switches left on shows
  Off rather than what it needs.

### Changed

- `GET /api/v1/settings/services` gives each field `clears`: for a secret saved there, the
  settings that removing it clears too.
