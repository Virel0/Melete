Decision: The admins' tunnel page and `GET /api/v1/tunnel/peers` give each peer's packets since it was added or Melete started: those with data the tunnel's stack sent it, how many of them it sent again (data from before where the connection had got to, smoltcp's keep-alives left out), and how many from it Melete dropped for being behind (WireGuard's queue to the stack, or the stack's own, full). The stack counts what it hands WireGuard, connection by connection, in memory only; a removed peer's counts go with it.

Why: Slow loading through the tunnel had no sign on the server: bytes in and out look the same whether a link loses one packet in a thousand or one in ten. Packets sent again say how lossy the path to a device is, and dropped ones say Melete itself is behind, which point to different fixes. Counting what the stack sends needs no change to smoltcp and keeps nothing about where a device is.

Date: 2026-11-29
