### Added

- Make room's automatic mode, off by default: when a library's disk has less free than the
  level set in Settings → Make room, it acts on that disk's suggestions by itself until what
  it expects to free covers the shortfall, compressing or swapping a title before moving one
  to the trash, at most a few titles a day. It never deletes anything: files wait 30 days in
  the trash, which counts as space on its way back. Each time it acts, an admin alert lists
  what it did, and the Make room page lists it with an Undo for each.
