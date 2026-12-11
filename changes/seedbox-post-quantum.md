### Added

- Admin health warns under System when the download server's SSH server agreed on a key exchange that
  isn't post-quantum (`seedbox_not_post_quantum`), as an OpenSSH older than 9.9 does: downloads
  keep working, but copies recorded on the way could be decrypted later by a quantum computer.
  The warning and the log name the key exchange only, never the download server.
