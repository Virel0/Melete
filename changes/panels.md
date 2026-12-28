### Added

- Panel by panel, in the web reader: a comic's panels one after the other, each as large as the
  screen allows, in the order the comic reads (right to left for manga). A page whose panels
  can't be told apart is shown whole.
- `GET /api/v1/books/editions/{id}/panels/{file}`: where a comic page's panels are, in reading
  order, for the apps to do the same.

### Fixed

- A tall page in the web reader is fitted to the window instead of losing its foot.
