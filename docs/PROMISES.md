# What Melete promises, and how to check it

Nobody should have to take a program's word for what it does with their files and their network.
Each promise here says what holds Melete to it and how to check it yourself. The last section says
what isn't promised.

"Tests" below run on every change, and a change that fails one can't be merged. They're in this
repository, as is everything a release is built from.

## Your files

**The library you already have is never renamed or moved, and nothing in it is deleted, except in
the cases listed below.**

- What holds it: `compose.yaml` mounts library folders read-only (`:ro`). Until you remove that,
  the system refuses every write, whatever Melete's code does.
- After you remove it, to let Melete import: it writes only files it brings home itself, never over
  one that's there (the system call used, `RENAME_NOREPLACE`, fails when the name is taken).
- What holds it: a test runs the container with library folders it *could* write to, scans, plays,
  converts and opens every page, and fails if a byte, a date or a name in them changed, or if
  anything else outside Melete's own two folders was written
  ([`tests/watched/watch.py`](../tests/watched/watch.py)).
- Check it: `find /path/to/movies -type f -printf '%P %s %T@\n' | sort > before.txt`, run Melete as
  long as you like, make `after.txt` the same way, and `diff` the two.

**A file only leaves its place in these cases.** Each time it's moved to `.melete-trash` at the top
of its library, can be put back from the Trash page, and is deleted after 30 days:

1. A better release you allowed upgrades to was imported and checked, and replaces it.
2. An admin picked it: on Make room (delete, swap or compress), under "Files that don't look right",
   or by saying that something Melete downloaded is the wrong film, episode, album or book.
3. Make room's automatic mode, off by default, below the free space an admin sets and up to a daily
   limit.
4. A manga chapter a downloaded volume contains, or a book a better download replaces: both off by
   default, and only for files Melete downloaded itself that haven't changed since.

A file you put in `.melete-trash` yourself is treated the same: Melete lists what it finds there
without a record, once it has been there a day, and deletes it 30 days after finding it.

**A download is never imported as something it isn't sure of.** When the name, the ids or the
running time don't fit one title only, it's held for an admin.

- What holds it: tests, among them the release names in Sonarr's, Radarr's and Lidarr's own tests
  ([`tests/fixtures/arr_names`](../tests/fixtures/arr_names/README.md)).

## Your network

**Nothing leaves the server until you turn a service on.** No telemetry, no crash reports, no check
for updates.

- What holds it: every service is off until its setting is on.
- The same test watches every connection the container makes. With nothing turned on, it must look
  up no name and connect to nothing; with services on, every name must be in the list below.
- Every address in the code is listed in [`OUTSIDE-ADDRESSES.md`](OUTSIDE-ADDRESSES.md) with what
  turns it on. A test fails when the code has one that isn't there.
- Every web request is made by one module (`src/proxy.rs`); a test and the linter refuse one made
  anywhere else.
- Melete's own firewall, off until an admin turns it on, lets it connect only to the addresses
  they allowed, each for one purpose, and each change takes their password again. It holds for
  Melete itself, so it guards against a mistake in Melete or someone who got into an admin's
  session, not against someone who took over the container: that takes a firewall outside it.
- Check it: watch the names your DNS server is asked for, or block the container's way out in your
  firewall and see that your library still plays.

**Services get only what they need to answer,** and nothing that names you: no account, no email,
and a `User-Agent` that says Melete and at most its version. What each is sent is in the
[README](../README.md#privacy).

**Melete never connects to other people's computers to share files.** Torrents run in Deluge on the
download server, Soulseek in slskd. There's no BitTorrent or Soulseek code in Melete.

**The web pages load nothing from elsewhere.**

- What holds it: a content security policy on every page (`default-src 'none'`, the rest `'self'`),
  which the browser enforces.
- Check it: the browser's network tab.

## Your accounts and keys

**Passwords and keys stay on the server.** Passwords are kept as Argon2id hashes; keys of outside
services are sealed (AES-256-GCM) with a key in a file only Melete's user can read. They're never in
logs, answers or addresses: in the code they're a type that prints as `<redacted>`.

**People see only what they may.** A test asks every documented route, as someone limited by age
rating and by library, with every id there is, and fails if any answer mentions a title hidden from
them.

## The program itself

**It runs with as little as possible**: no root, no Linux capabilities, a read-only root file
system and no access to Docker (`compose.yaml`). As shipped, the only programs it starts are
ffmpeg, ffprobe, bsdtar (for comics packed as RAR or 7z) and itself, and the only port it opens is
8100. HTTPS and the WireGuard tunnel, both off, open one more each; a Tailscale client is asked for
its state only when you give its path. Pieria, a media reader the image also holds, is started only
once an admin turns on something that uses it ([`docs/PIERIA.md`](PIERIA.md)).

- What holds it: the watched run above fails on any other program or port.
- Check it: `docker inspect melete`.

**The release you run is built from this code.** Images are built by GitHub's servers from a tagged
commit, with a signed statement saying so.

- Check it: [Checking a release](../README.md#checking-a-release).

**The decisions this rests on are proved, not only tested:** which addresses count as private,
which way in a connection belongs to, that a path others name stays in its folder, and that a
`.torrent` file is never read past its end.

- What holds it: [`proofs/`](../proofs/README.md), where a model checker looks for any input that
  would break them, on every change.
- Check it: run them yourself, or read the claims in `proofs/src/proofs.rs`.

**What reads files and answers from strangers is fuzzed:** torrents, release names, indexers'
answers, subtitles, lyrics, comics and books. A broken one may be refused, but doesn't crash Melete
or lead it out of a folder, as far as fuzzing can find.

- What holds it: changed inputs tried on every change, and for longer each week.
- Check it: [`docs/FUZZING.md`](FUZZING.md) says how to run it.

## What isn't promised

- **It hasn't been reviewed by an outside security firm.** Reports are welcome:
  [`SECURITY.md`](../SECURITY.md).
- **A file made to attack a media program is a real risk.** `ffmpeg` and `ffprobe` open every
  video, with the same access Melete has. The container limits what they could reach; it doesn't
  keep them from the data folder.
- **Services you turn on see your server's address,** unless you send them through a proxy or VPN.
- **An admin can do anything an admin can**: whoever has an admin's password can turn services on
  and empty the trash.
- **Files outside the library are Melete's**: its data and transcode folders are written and tidied
  freely.
- **It's younger than the programs it replaces.** What has been tested, and on what, is in
  [`TESTED.md`](TESTED.md).