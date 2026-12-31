# What has been tested, and what hasn't

Melete is younger than the programs it replaces. This page says where its confidence comes from and
where it ends, so you can judge what to rely on.

## Tested on every change

About 3,500 tests of the server and 270 of the web pages run before a change is merged, with
nothing mocked where the real thing can run:

- **Real video and sound.** Clips are made and converted with the same ffmpeg the container ships,
  and what comes out is read back: every part of a conversion, seeking, copying, HDR, subtitles,
  gapless music, interlaced television.
- **Real files.** Scans, imports, upgrades and the trash run on real folders, with files that
  vanish, change, are cut short or have odd names, and shares that go away halfway.
- **Stand-in services.** TMDB, MusicBrainz, indexers, Deluge, an SFTP server, slskd and the rest
  are small servers that answer as the real ones do, errors, timeouts and rate limits included.
- **The container itself**, started from `compose.yaml` and watched from outside: where it connects,
  what it writes, what it starts ([`tests/watched`](../tests/watched/watch.py)).
- **Every route of the API** against its published description, and as people with restricted
  access.

## Learned from older programs

Jellyfin, Sonarr, Radarr, Lidarr and Prowlarr have years of fixed bugs behind them. Two things were
taken from that:

- **The release names in Sonarr's, Radarr's and Lidarr's tests** are read by Melete on each change:
  about 2,000 checks of titles, seasons, episodes, years, qualities, languages and groups. Where
  Melete reads one another way on purpose, the reason is written down ([the
  list](../tests/fixtures/arr_names/README.md)).
- **Their fixed bugs, topic by topic**: imports, scans, downloads, choosing a release, playing,
  sign-in and Soulseek. Each that could happen in Melete was looked for in its code; those that did
  were fixed, and got a test. It's a selection, not every bug those programs ever had.

## Tried by hand

- The container on Linux on 64-bit Intel and AMD processors, one without AVX included. It isn't
  built for ARM.
- Conversion on NVIDIA and Intel graphics chips.
- A library of thousands of files: a first scan, and an upgrade from the version before that left
  every file as it was.
- The web pages in Chromium.

## Not tested, or not enough

- **Conversion on AMD graphics chips**, and on older Intel ones (the `i965` driver).
- **Firefox and Safari.** The pages are written to what both are documented to do, but aren't gone
  through in them for each release.
- **Interlaced video on real graphics chips**: only the command lines are checked, and the
  conversion on a processor.
- **Many people at once.** It's made for a household; how it does with dozens watching isn't known.
- **Every service's odd days.** Stand-ins do what the real services were seen or documented to do.
  A service that changes its answers is noticed only when it does: indexers that keep failing raise
  an alert.
- **What a service leads to.** The watched run answers no request, so an address Melete only learns
  from an answer (a picture's, say) isn't seen there; the list of addresses covers those from the
  code.
- **An outside security review.** There hasn't been one.

Something behaves differently for you? [Open an issue](https://github.com/Virel0/Melete/issues)
with what you run it on.