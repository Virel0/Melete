### Fixed

- A Soulseek download nothing comes of for a day makes way for the next source; after three days, one
  with no other source, or that stopped partway, fails and is searched for again. It used to wait for
  good behind a user who had gone away.
- A book or comic whose Soulseek user failed is tried from another user next, not the same one again.
- A download from Soulseek isn't marked as failed while slskd is still being asked for its files.
- slskd being signed out no longer counts against the user a download was to come from.
