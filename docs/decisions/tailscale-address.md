Decision: Accept an explicit auto request only during an operator-enabled
local Tailscale check. Return one eligible local server IP matching the
playback device's IP version. Refuse an ambiguous result.

Why: An admin may know the player's IP without knowing which server
address to enter. Asking the local daemon for its own status avoids
scanning the network or requesting a list of other devices. A single
snapshot supplies the address and its running state. The admin still
controls the server port, rule and device address.

Date: 2026-12-26
