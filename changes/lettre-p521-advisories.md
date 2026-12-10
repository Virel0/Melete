### Security

- lettre 0.11.26, for RUSTSEC-2026-0665 to RUSTSEC-2026-0669 (reading emails outside a
  `FileTransport` folder, quadratic line-ending conversion, predictable MIME boundaries on wasm,
  and header and SMTP command injection through line breaks), and p521 0.14.1 (through russh),
  for RUSTSEC-2026-0662 (private keys could leak through its digest signing). Melete sends
  alerts by SMTP only, with headers of its own, and makes Ed25519 keys only.
