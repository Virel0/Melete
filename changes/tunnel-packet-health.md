### Added

- The tunnel page shows, for each peer, how many of the packets Melete sent it had to be sent
  again because they were lost on the way, and any of its own Melete dropped for being behind.
  A few in a hundred sent again means a link, mostly the device's own Wi-Fi or mobile, that
  slows everything through the tunnel down. The tunnel's peer list in the API has them too.
