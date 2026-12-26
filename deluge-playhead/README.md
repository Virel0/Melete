# MeletePlayhead for Deluge 2

This optional daemon plugin lets an administrator request short-lived
libtorrent piece deadlines for Melete watch-only streams. It uses Deluge's
existing authenticated Web RPC connection. It opens no ports and stores
no data on disk. Install only on a daemon you administer or where the
provider explicitly permits custom daemon plugins. A pinned SFTP login
alone does not grant permission to install software.

## Build and enable

1. Check the daemon's Python major and minor versions and whether the
   provider permits third-party plugins. Use a matching local Python with
   setuptools that supports the Deluge egg format.
2. From this directory run the offline tests and build.

   ```sh
   python3 -B -m unittest test_playhead
   python3 -B setup.py bdist_egg
   ```

3. Through the authorized Deluge plugin installer, install the egg in
   `dist/` on the **daemon**, then enable **MeletePlayhead**. Reconnect
   Deluge Web to the daemon if its list of RPC methods is stale.
   The Web session's daemon account needs admin rights. Leave the plugin
   disabled if another scheduler owns deadlines for these same pieces.
4. To remove, disable the plugin and remove its egg using the provider's
   normal plugin management procedure. Disabling releases active deadlines.

## Scope

The admin-only RPC `meleteplayhead.seek_v1` takes the torrent hash, SHA-256
of its exact UTF-8 save folder without trailing slashes, file index,
torrent-relative piece number and a random 128-bit lease ID in lowercase
hex. Passing null for the piece releases that lease. The daemon requires an
active download in a reserved `melete-watch-<32 hex digits>` folder with
completed moves disabled, a wanted file, and a piece intersecting that file.
A shared edge piece may include bytes of a neighbor. The plugin never
changes peer discovery, global settings, file priorities or queue order.

At most eight torrents have windows. Each window spans at most eight pieces
or 16 MiB, whichever is smaller. Complete or skipped pieces are left alone.
Deadlines start immediately and increase by 500 ms per piece. A seek replaces
the previous window. Deadlines expire after eight seconds without renewal.
The plugin needs Python bindings with both `set_piece_deadline` and
`reset_piece_deadline`. Unsupported calls return false. These hints cannot
supply missing peers. The offline tests use fakes and do not certify a
particular host's Deluge, libtorrent or plugin policy.

## Checking the installed bindings

In a fresh network-disabled container with Deluge and libtorrent installed,
run `python3 -B check_bindings.py` from this directory. The script uses
a temporary configuration and a trackerless synthetic torrent. It registers
the method on a non-listening Deluge RPC server, checks its authorization
level and calls it directly for two playback positions and a release. It
doesn't exercise the Web proxy or connect to an existing daemon. The test
was run with Debian 13's `deluge-common` and `python3-libtorrent`.
