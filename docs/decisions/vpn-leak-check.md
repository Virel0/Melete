Decision: An admin can check the VPN for leaks. ipify is asked which address it sees over IPv4 and
IPv6, once directly and once through the proxy, and Mullvad's DNS check which servers look names up
through the proxy, at a random name. The household's own address is compared in memory, never
stored, logged or answered; the regular check of the VPN compares with it until Melete restarts.
An IPv6 address in the same /64 counts as the household's. Who looks names up is named, and only an
address of the household's own counts as a leak there.

Why: Only something outside can say which address it sees. ipify was already used for the proxy's
own test, and answers with an address and nothing else. The DNS check is reached over HTTPS and
says who runs each server, which is what an admin needs to recognise their internet provider;
Melete can't know that name without sending the household's address somewhere else.

Date: 2026-12-26
