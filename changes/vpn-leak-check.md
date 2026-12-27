### Added

- Check for leaks, on the VPN's card under Outside services: whether what goes through the VPN
  comes out at your own address, over IPv4 or IPv6, and who looks names up for it. It asks ipify
  and Mullvad's DNS check, only when you press it, and says first what they see. From then on the
  VPN's regular check also says at once when the tunnel comes out at your own address, which is
  only kept in memory (`POST /api/v1/vpn/leak-check`).
