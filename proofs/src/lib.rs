//! What Kani proves about Melete's own code. Each `#[kani::proof]` holds for every value
//! `kani::any()` can take, not for examples: the solver looks for one that breaks it.
#![allow(dead_code, reason = "each file has more in it than what's proved")]

#[path = "../../src/proxy/addresses.rs"]
mod addresses;
#[path = "../../src/deluge/bencode.rs"]
mod bencode;
#[path = "../../src/ways_in/net.rs"]
mod net;
#[path = "../../src/paths.rs"]
mod paths;

#[cfg(kani)]
mod proofs;
