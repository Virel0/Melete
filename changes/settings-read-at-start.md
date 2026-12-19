### Added

- Settings for what Melete reads when it starts, beside the ports compose publishes: the
  tunnel's outside address and range (a new "Melete's own tunnel" page), HTTPS's PROXY
  protocol (a new "HTTPS" page) and how many videos are converted at once (Transcoding, under
  Features). `.env` still wins when it sets them, and a change counts from Melete's next start.
  The tunnel and HTTPS pages say which compose file to add and what to set in `.env` first.
- The PROXY protocol kept in Settings is ignored while HTTPS is off, rather than stopping
  Melete from starting; System status says so (`setting_ignored`), and where to turn it off.

### Changed

- `compose.tunnel.yaml` no longer needs `MELETE_TUNNEL_ENDPOINT` in `.env`: it can be set in
  Settings instead. Melete still refuses to start with the tunnel's port set and no address.
