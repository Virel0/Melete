### Fixed

- A request to an outside service that fails before any answer now says why underneath, such
  as "DNS couldn't find the name", "the connection was refused", "it didn't answer in time"
  or "the TLS connection failed", instead of only "error sending request". An indexer that
  can't be reached shows the same. The service's address and key still aren't shown.
