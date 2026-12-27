### Added

- Library playback can use Pieria to find segment boundaries for copied video
  in selected MP4 and M4V files. Set `MELETE_PIERIA_COPY_INDEX` in a build
  with the `pieria` feature to opt in. Other files still use ffprobe.
