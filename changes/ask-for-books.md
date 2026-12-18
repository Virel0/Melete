### Added

- Requests for books, audiobooks and comics (`POST /api/v1/requests/books`): a book or an
  audiobook by its title and author, a comic or manga series whole, from a volume on, or some
  volumes, each in the requester's language unless they name one. A manga is wanted coloured,
  black-and-white or either: as asked, else the requester's own preference, else the admins'
  default. Approved ones join the wanted lists for books and comics; what's in a library the
  requester may see already is refused.
