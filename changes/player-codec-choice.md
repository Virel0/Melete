### Changed

- The web player, and a watch party's guests, ask for an HEVC or AV1 conversion where it gains
  something and the browser decodes it in hardware: an HDR10 or HLG file on an HDR display
  keeps its HDR in 10 bits, and a picture above 1440 lines keeps its size under a bitrate limit.
  AV1 comes before HEVC; everything else stays H.264. A conversion that fails to play in HEVC or
  AV1 is asked for again in H.264, once. The playback report says which codec was asked for and
  why. Playing a file as it is, or with its video copied, is decided as before.
