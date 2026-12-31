### Added

- "Search all missing" for wanted songs, on the Songs page: every song that isn't in the library
  or on its way is searched for on Soulseek, one at a time. The page also says how many songs
  still wait for their first search, how many are searched for again, and when the next searches
  are.
- When slskd waits because Gluetun runs without knowing its public address, Melete says so
  wherever it asks slskd, under System, and by an admin alert once it has lasted three checks:
  "slskd is waiting for the VPN: Gluetun is running but doesn't know its public address. Restart
  the VPN."

### Changed

- A wanted song Soulseek had nothing right for after three more searches is searched for again
  once a month, where it was given up on. Up to 30 songs an hour are searched for again, up from
  10; first searches stay at 60 an hour.

### Fixed

- A search for a wanted song that slskd didn't answer, as while its VPN was down, counted as one
  of the song's three tries, so a long list could be given up on without one real search. Only
  answered searches count now, and the songs that lost tries this way get them back.
