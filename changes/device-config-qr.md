### Added

- A household device's WireGuard config, when Melete makes its key pair, comes with a QR code
  to scan from the WireGuard app and a Download config button, as a guest's invite does.
- `GET /api/v1/tunnel/devices` gives `server`, where Melete answers through its own tunnel, so
  an app can turn there when Melete's usual address doesn't answer.
