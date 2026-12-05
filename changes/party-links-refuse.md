### Changed

- A watch party link that can't let anyone in any more (used up, past its day, taken back, or
  its party over) no longer opens a page saying so: the server answers it with nothing at all.
  Links now name their invite in the address by a lookup that lets no one in
  (`/g/{lookup}#/guest/{secret}`), the secret still only after `#`. Links made before this show
  a blank page once they can't let anyone in.
