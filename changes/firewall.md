### Added

- A firewall of Melete's own, off by default: while it's on, Melete connects only to the addresses
  an admin allowed, each for one purpose (`GET` and `PUT /api/v1/admin/firewall`). Everything else
  is refused and listed, to allow or leave. Each change takes the admin's password again. So do
  making someone an admin and resetting another admin's password while it's on. `melete firewall
  off` turns it off from the container.
