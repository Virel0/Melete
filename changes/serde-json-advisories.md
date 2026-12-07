### Security

- serde_json 1.0.157, for RUSTSEC-2026-0649 (deserializing a `RawValue` from a map skipped JSON
  validation) and RUSTSEC-2026-0650 (parsing a `Value` from untrusted input could overflow the
  stack).
