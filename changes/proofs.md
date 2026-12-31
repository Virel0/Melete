### Security

- The decisions Melete's safety rests on are now proved with a model checker on every change, not
  only tested: which addresses are private, which way in a connection belongs to, that a path named
  by someone else stays in its folder, and that a `.torrent` file is never read past its end. See
  `proofs/README.md`.

### Fixed

- A link-local address written as IPv6 (`::ffff:169.254.0.1`) counts as local, as it does written
  the usual way. Writing the proofs showed it didn't.
