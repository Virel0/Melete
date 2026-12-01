### Fixed

- Searches for upgrades search a season first when two or more of its episodes are below their
  profile's cutoff, so a season pack can upgrade them in one download. Each copy in the pack is
  judged against the file it would replace, as packs already are in searches for what's missing:
  a file as good is kept, and what's missing from the season comes too. The episodes the pack
  doesn't take are then searched for one by one, as before.
- A batch of episodes numbered from the first with no brackets and no spaces around its dash,
  as in "[Group] Show 001-574 [1080p]", is read as that range of episodes rather than as part of
  the show's name.
