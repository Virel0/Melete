### Changed

- A guest's invite link that has been used, has run out, or whose party has ended shows only
  "This link doesn't work. Ask for a new one.": the page asks first, with
  `POST /api/v1/party/invite-check`, which answers only whether the link can let someone in.
  A guest already in the party who opens their link again goes back to it.

### Fixed

- A watch party whose film or episode is replaced by an upgrade, or renamed, while it plays
  goes on with the new file, and what it counts down to next follows too; before, nobody in it
  could pause, and guests' streams stopped. A lasting party keeps its place and what it has
  watched across such a change, as each member's own progress does.
- A household member in a watch party isn't told the title the host's player counts down to
  next when their account can't see it; `up_next` is null for them.
- Opening a lasting party you aren't in answers as for a party that doesn't exist, whatever
  its session plays.
- A position past a week (`position_ms` over 604800000), from a household device or a guest,
  is refused, and a countdown time (`starts_at`) before 0 or past the end of the year 9999 too;
  before, either could leave a party failing every read, and its devices' event streams with
  it.
- A party's or guest's name made only of invisible characters (zero-width spaces, direction
  marks and the like) is refused, as an empty one is.
- A member's play, pause or seek made just as the host moved the party to another file can no
  longer put the old file back: it's refused as made against an old version.

