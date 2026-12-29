# Stream without importing

Deluge on the download server talks to the torrent swarm. Melete reads
the chosen video over SFTP, verifies the pieces and sends video to the
signed-in browser. Your home server needs a reliable connection to the
download server. It does not need to join the swarm or import the movie.

**Allow enough space on the download server for the whole torrent.**
Deluge may finish downloading and continue seeding. A browser can buffer
video locally. Watching from start to finish still uses bandwidth for the
whole video. Deluge and the provider can observe the download and reads.

## Set up the server

1. As an administrator, open **System → Downloading**. Configure Deluge
   and a [pinned SFTP folder](seedbox-folder-discovery.md) dedicated to
   downloads. Verify the host key with the provider. Use HTTPS for remote
   access and keep passwords out of URLs.
2. Enable **Download torrents** and **Preview video downloads** in
   Deluge settings. The environment equivalents are
   `MELETE_DOWNLOADS=on` and `MELETE_DOWNLOAD_PREVIEWS=on`. Save the
   settings and use an uncapped connection. The seedbox must allow
   Deluge to create a fresh subfolder in the mapped directory.

## Start and watch

1. In a movie or series search, choose an accepted torrent result and
   select **Stream without importing**. Confirm **Start stream**. Use a
   torrent file with v1 piece hashes. Magnet-only results and torrents
   already in Deluge cannot start this way.
2. In the Queue under **Your streams**, select **Choose video**. If
   Deluge returns an empty list, the panel checks three more times.
   Closing it cancels those checks. If the files still have not appeared,
   check Deluge and try **Choose video** later. If the start reply was
   lost, check both the Queue and Deluge before trying to start again.
3. Select the file. Watch-only videos open paused by default. Check
   buffering or press Play. Seeking needs the pieces around the new
   position. Browser support varies by container, video and audio codec.
4. For missing pieces, an accepted public result from the same search
   may offer **Stream as possible backup**. Starting it is a separate
   download. Keep both streams open in this login. Melete checks the
   bytes against the original piece before using them. A different cut
   or encode may be unusable even if the names and sizes look similar.

## Stop and clean up

**Close preview** stops this player. **End stream** closes Melete access
in this login, including other tabs. Access expires after six hours and
does not survive a server restart. Check each backup separately.

Deluge keeps the data by default. **Allow remote deletion** applies only
to the new stream and may be declined. If accepted, Melete can remove
the whole torrent and its files when access ends or after 30 idle minutes,
provided the download finishes and seeding and ownership checks pass
before expiry. Shared destinations can prevent cleanup. Check Deluge for
anything left behind. Using a normal managed download's preview still
allows its scheduled library import.
