Decision: With Gluetun's control server set up, Melete asks it every 3 minutes how the tunnel is.
Stopped, on without an address after having had one, or not answering, three checks in a row, is a
problem under System and an alert; so is coming back an alert. A tunnel an admin stopped from
Melete is left alone. Another country and a lost forwarded port are notes. What's known stays in
memory, and alerts say only that it's the VPN and what happened.

Why: Gluetun's firewall stops traffic while the tunnel is down, but nobody was told, so what goes
through it just stood still. Gluetun reports its VPN as running while it still tries to connect,
so its missing address is what tells. Three checks let a reconnection or a restarted container
pass without a word.

Date: 2026-12-26
