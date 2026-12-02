### Security

- Melete's own TLS (its HTTPS and its connections out, to TMDB, indexers, the proxy and the
  certificate authority) offers the hybrid post-quantum key exchange X25519MLKEM768 first
  rather than plain X25519, so traffic recorded now can't be read later by breaking X25519
  alone. Browsers already offered it first, and Melete's HTTPS took their choice; this makes it
  Melete's own first choice too. Certificates are unchanged: post-quantum ones aren't issued
  publicly yet, and a signature only matters while connecting.
