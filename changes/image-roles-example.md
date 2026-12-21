### Fixed

- The image builds again: the Dockerfile copies `gluetun-roles.example.toml`, which the VPN's new
  values are made from, and a test checks that every file the build compiles in is copied.
