### Changed

- Long watch-only ranges keep up to 4 MiB of SFTP replies in flight to
  help higher bitrate videos on a distant seedbox. A seek or cancellation
  can discard more pending data.
