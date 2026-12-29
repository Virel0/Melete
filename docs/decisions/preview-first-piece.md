Decision: Treat a missing file as pending only when Deluge still lists that active file
at zero progress and Melete has its piece table. A verified read can use the existing
backup checks or ask the player to retry. A fresh request checks the mapping and opens
the file again. Refuse links, invalid paths, other SFTP errors and missing files that
Deluge reports as started or complete.

Why: Deluge can list the video before its first write. The existing piece checks can
handle an unavailable first read without creating a local copy, opening a new torrent
or releasing unverified bytes.

Date: 2026-12-28
