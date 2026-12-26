Decision: On a range request for a live selector belonging to this login,
begin key exchange with the configured seedbox while checking Deluge.
Keep the same proxy path and pinned key. The operator can observe an
SSH connection attempt even if a later check refuses playback.

Why: Reconnecting and rechecking a torrent over a distant link adds two
independent waits to the first bytes of every seek. Only overlap the
credential-free handshake. Require the current hash, file, selection
and authorization before sending the SFTP credentials. Check access again
before opening the file. Keep one 30-second limit around this work and
never cache authenticated transport across requests. Listing candidates
and files does not initiate a handshake.

Date: 2026-12-25
