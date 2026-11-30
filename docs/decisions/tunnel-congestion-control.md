Decision: The tunnel's TCP/IP stack (smoltcp) uses Cubic congestion control on every connection, smoltcp's `socket-tcp-cubic` feature, with nothing more added to the build: a new connection starts with a couple of packets and grows its sending as the peer's acknowledgements come back, and backs off when packets are lost.

Why: Without congestion control smoltcp sends as much as the peer's window allows at once, every time. Wi-Fi, mobile data and a home router's upload have short queues that drop part of a burst like that, and smoltcp waits at least a second before sending a lost packet again, so each loss held a cover, a page or a stream for a second or more. Cubic is what Linux, Windows and macOS use, and smoltcp has it built in.

Date: 2026-11-29
