### Added

- The image has a healthcheck (`melete healthcheck`), so a Melete that stops answering shows as
  unhealthy, and the server has a watchdog: when it hasn't answered its own health check for two
  minutes, it ends, and the container's restart policy starts it again.
