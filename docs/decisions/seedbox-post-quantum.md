Decision: Each connection to the download server notes the key exchange its SSH handshake agreed on, and while the latest one isn't post-quantum (mlkem768x25519-sha256, or OpenSSH's sntrup761x25519-sha512), admin health shows a problem under System that names it and what fixes it: a download server on OpenSSH 9.9 or later. The connection isn't refused. The log says the key exchange's name when it changes, and nothing about the download server. It's kept in memory, so after a restart it's known again at the next connection.

Why: Melete offers the post-quantum exchange first, but a server that doesn't know it falls back to a classical one without either side saying so, and traffic recorded now could be decrypted once a large enough quantum computer exists. Refusing would stop downloads over something only the provider can change, so the admin is told instead.

Date: 2026-12-09
