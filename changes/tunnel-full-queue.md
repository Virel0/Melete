### Fixed

- Melete's own tunnel no longer drops its own packets when it sends faster than WireGuard
  encrypts them, as several downloads at once can. It dropped what didn't fit in the queue,
  and each connection that lost a packet that way waited a second or more to send it again;
  it now holds them until there's room.
