### Added

- Play a chosen file when a movie or an episode has several: each row of its file list has
  Play, and an episode's files are listed for everyone once it has more than one. The play
  button still picks one by itself.
- `POST /files/{id}/play` takes what the file is played as (`movie`, `series`, or `series`
  with `season` and `episode`) and answers 409 (`not_its_file`) for a file that isn't one of
  its files. The web player says it with every play.
