### Fixed

- When Deluge playhead hints are enabled, a late read from before a seek can no longer
  request priority for the old position and delay a hint for the current one.
