# Proofs

A test tries examples. A proof holds for every input there can be. The small decisions Melete's
safety rests on are proved here with [Kani](https://github.com/model-checking/kani), a model
checker for Rust: it turns the code into a formula and has a solver look for any input that breaks
what's claimed.

What's proved is the code that ships: `src/lib.rs` here compiles the files from Melete's own `src/`,
not copies. CI runs every proof on every change.

| Proved | Code | For |
|--------|------|-----|
| An address an outside answer names is refused exactly when it's this machine's, a private network's, link-local, shared or unspecified, also when it's IPv4 written as IPv6 | `src/proxy/addresses.rs` | every IPv4 and IPv6 address |
| A way in's range holds exactly the addresses that share its first bits | `src/ways_in/net.rs` | every address and every range size |
| A path passes as plain exactly when every part of it is a name (not empty, `.` or `..`), so it can't lead out of its folder; and climbing with `..` is always seen | `src/paths.rs` | every ASCII path of up to 12 characters |
| Reading a `.torrent` file's strings and skipping its values never reads past the end, never overflows, and always moves on | `src/deluge/bencode.rs` | any 8 bytes, and any length of up to 21 digits |

What a proof doesn't say: that the rest of the code asks these functions when it should (tests and
review cover that), or that the claim itself is the right one. Read `src/proofs.rs`: the claims are
short on purpose.

To run them:

```sh
cargo install --locked --version 0.69.0 kani-verifier
cargo kani setup
cd proofs && cargo kani
```
