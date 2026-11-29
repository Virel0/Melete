### Fixed

- HTTPS set up before Certificates is on (`MELETE_TLS_BIND` with no certificate files, as
  `compose.tls-acme.yaml` sets it) no longer stops Melete starting. HTTPS starts with a
  stand-in certificate no browser trusts, says so in the log, and takes up the one
  Certificates gets with no restart. That's the order the TLS-ALPN challenge needs, as it
  can't be saved until HTTPS is set. One certificate file without the other is still refused.
