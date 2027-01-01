# Melete

[![CI](https://github.com/Virel0/Melete/actions/workflows/ci.yml/badge.svg)](https://github.com/Virel0/Melete/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

Melete is a home media server in one Rust program and one Docker container. It does the work
of Jellyfin, Sonarr, Radarr, Lidarr and Prowlarr: it serves a household's movies, series and
music, and finds, downloads and imports what the household asks for. Everything lives in one
SQLite database, so nothing has to guess what another app did.

It adopts an existing library where it is. Library folders are mounted read-only until
automation is turned on, and Melete never renames, moves or deletes what is already there. The
one exception, once automation is on: a file replaced by a confirmed upgrade, or removed by an
admin or by the Make room rules an admin turned on, goes to its library's `.melete-trash` folder
and is deleted 30 days later.

Finding and downloading are optional. Until an admin sets up where to search (indexers or
Soulseek) and how to download, Melete only serves the library that is already there.

The design and every decision behind it, with the reasons, are in
[`docs/DESIGN.md`](docs/DESIGN.md).

## Legal use

Melete manages a media library you own or have the right to use. It doesn't host, index or
provide any content, and it isn't affiliated with any indexer, tracker or other service it can
connect to. You are responsible for following the laws where you live: don't use it to download
or share material you don't have the rights to.

## Features

**Watching**
- Movies, series and anime libraries, adopted as they are: folder and file names are read,
  nothing is renamed. `.nfo` files, local artwork, extras and subtitle files beside a video are
  used.
- Strict matching to TMDB (an id in the folder name wins; otherwise exactly one result must
  fit), and matching by hand for the rest.
- Direct play with byte ranges, or HLS conversion with ffmpeg on the CPU, an NVIDIA GPU (NVENC,
  with tone mapping) or an Intel or AMD one (VA-API), falling back to the CPU when the GPU stops
  working.
- Subtitles as WebVTT or burned in, audio and subtitle language preferences per user, and
  optional subtitles from OpenSubtitles.
- Resume, Continue watching, Next up, My List, a calendar of upcoming episodes and releases,
  cast and collections, chapters, and optional intro and credit detection, seek-bar previews and
  offline copies for devices.

**Listening**
- Music libraries with tags read in-process, optional MusicBrainz matching, covers, cover
  colours, classical music by composer and work, lyrics (local `.lrc` files or LRCLIB), lyrics
  search, translation and pronunciation, and optional readings in Latin letters and English
  for titles and names in other scripts, found by search too.
- Streaming with conversion for the device and gapless information, play history, likes,
  playlists and pins kept the same on every device, listening together, and ambient mixes.
- Audio analysis in the background (loudness, tempo, beat grid, key, arrangement) for the
  apps' Next and Discover, and an optional Auto DJ that mixes on the parts of each track, split
  by an optional separator container.

**Getting more**
- Wanted lists for movies, series, artists, albums and songs, imported from Radarr, Sonarr and
  Lidarr or added by hand, with quality profiles and custom formats imported from them and
  editable in Melete.
- Indexers imported from Prowlarr, any Torznab indexer added by hand, and some public trackers, with EBookBay and the
  Internet Archive for books.
  Every release decision is stored with its scoring breakdown, so "why did it grab this?" has an
  answer.
- Downloads through Deluge on a download server (a seedbox, say), copied home over SFTP with
  the host key pinned, and imported into the right folder; music also through Soulseek via
  slskd. RSS sync, upgrades, a blocklist, and import lists from TMDB, IMDb and Rotten Tomatoes.
- [Stream without importing](docs/streaming/watch-only.md) lets an admin watch a video
  through a download server without keeping a library copy at home.
- Requests: anyone signed in can ask for a movie, a series, an artist, an album or a song, and
  follow its progress; admins approve or let requests through at once.

**Running it**
- A web UI built into the binary: Watch, Listen and Manage. Plain HTML, CSS and JavaScript
  modules, with no outside requests and no build step.
- A documented API (`/api/v1`, OpenAPI at `/api/v1/openapi.json`) for the client apps.
- Users with passwords, per-device sessions, scoped API keys, Quick Connect, optional sign-in
  through your own OpenID Connect provider, and per-user libraries and age ratings.
- Ways in: what each network (home, a VPN, a reverse proxy) may reach, by the address
  connections come from. See [`docs/REMOTE-ACCESS.md`](docs/REMOTE-ACCESS.md).
- Daily database backups and a restore command.

## Client apps

Melete serves its own web UI, and two native apps are built against its API:

- **Mneme** for video.
- **Aoide** for music. Melete keeps Aoide's sync store (playlists, likes, play history) and its
  `/aoide/*` endpoints.

## Install with Docker Compose

You need Docker with the Compose plugin. Melete runs as uid 10001, or a user you choose (see
[Running as another user](#running-as-another-user)), with a read-only root filesystem and no
capabilities.

1. Clone this repository on the server, or check out a release's tag (`git checkout v0.17.0`).
2. Copy `.env.example` to `.env` next to `compose.yaml` and set the folders. Each must exist;
   compose stops rather than let Docker create a missing one as root.

   ```sh
   # The data folder: the database, caches and backups.
   MELETE_CONFIG_DIR=/path/to/melete/config
   # Converted segments and offline copies.
   MELETE_TRANSCODE_DIR=/path/to/melete/transcode
   MELETE_MOVIES_DIR=/path/to/movies
   MELETE_SHOWS_DIR=/path/to/shows
   MELETE_ANIME_DIR=/path/to/anime
   MELETE_MUSIC_DIR=/path/to/music
   ```

   The config and transcode folders must be writable by Melete's user, uid 10001 unless you
   choose another, and the libraries readable by it:

   ```sh
   sudo install -d -o 10001 -g 10001 /path/to/melete/config /path/to/melete/transcode
   ```

   Never commit `.env`: it can hold passwords and keys.

   `.env` holds only what must exist before Melete starts: the folders, keys and passwords, and
   connections such as the download server's, each optional and left empty in the example. The
   services' other settings, such as turning MusicBrainz or lyrics on, are listed commented out:
   they're usually set in the web UI, under Settings → Outside services. A value set in `.env`
   wins and can't be changed from the web UI, so uncomment one only to fix it for good.
3. Choose the image in `.env`; `compose.yaml` itself needn't change. It runs the release it
   names, `ghcr.io/virel0/melete:0.17.0`. To pin it by its digest (see
   [Checking a release](#checking-a-release)), or to run another version:

   ```sh
   MELETE_IMAGE=ghcr.io/virel0/melete:0.17.0@sha256:<digest>
   ```

   The stem separator and the trailer downloader have their own (`MELETE_STEMS_IMAGE`,
   `MELETE_TRAILERS_IMAGE`). Each image checks which service it runs as, so a digest on the
   wrong variable stops at once, saying which variable to check.

   To build from this repository instead, for development, add `compose.build.yaml`; the
   first build takes a while, and `docker compose up -d --build` builds again after a change:

   ```sh
   COMPOSE_FILE=compose.yaml:compose.build.yaml
   ```
4. Transcoding runs on the CPU unless `.env` says otherwise. With an NVIDIA GPU, add
   `compose.nvidia.yaml`, which gives Melete the GPU and sets `MELETE_HWACCEL=nvenc`; the host
   needs the NVIDIA driver and the NVIDIA Container Toolkit:

   ```sh
   COMPOSE_FILE=compose.yaml:compose.nvidia.yaml
   ```

   With an Intel or AMD graphics chip, as most laptops and small computers have built in, add
   `compose.vaapi.yaml` instead, and the number of the group that may use the chip, which
   `stat -c %g /dev/dri/renderD128` prints:

   ```sh
   COMPOSE_FILE=compose.yaml:compose.vaapi.yaml
   MELETE_RENDER_GROUP=<the number>
   ```

   Melete tries the chip when it starts, and converts on the CPU what the chip can't. If it
   can't be used at all, Manage → System says why. AMD chips haven't been tried on real hardware
   yet.

   Keep any other optional files after it, separated by `:`. `MELETE_HWACCEL` in `.env` still
   wins: `none` for the CPU, `nvenc` for an NVIDIA GPU, `vaapi` for an Intel or AMD one.
5. The libraries are movies, shows, anime (shows in the anime category) and music, from the
   folders in step 2. `compose.yaml` sets each as
   `MELETE_LIBRARY_<NAME>=<kind>[,<category>]:<path>`, where the kind is `movies`, `shows`,
   `music`, `books`, `comics` or `audiobooks` and the category `anime` or `kids` (for movies
   and shows) or `manga` (for comics). To add or drop one, see
   [Other library folders](#other-library-folders); `compose.yaml` needn't change.
6. Start it:

   ```sh
   docker compose up -d
   docker compose logs -f melete   # wait for "scan finished"
   ```

The web UI is at `http://<server>:8100/`.

### Updating

Read the release's notes, then name the new version in `MELETE_IMAGE` (the notes give it pinned
by its digest, as a line to paste into `.env`, and the same for the separator and the trailer
downloader), or, when it's unset, update this repository's checkout: its `compose.yaml` names
the newest release. Then:

```sh
docker compose pull
docker compose up -d
```

Melete backs up its database before a new version changes it (see
[Backups and restore](#backups-and-restore)).

A checkout from before `compose.nvidia.yaml` reserved the NVIDIA GPU in `compose.yaml` itself.
If you transcode on one, add `compose.nvidia.yaml` to `COMPOSE_FILE` when you update (install
step 4), or Melete transcodes on the CPU. Library changes made in `compose.yaml` itself move to
a `compose.local.yaml` the same way ([Other library folders](#other-library-folders)).

### First run

Create the first admin. The command prints a generated password once:

```sh
docker exec melete melete user add alice --admin
```

Sign in and change the password under Settings. More users can be added from the web UI or
with `melete user add <name>`; `melete user reset-password <name>` sets a new one and signs
that user out everywhere.

Outside services (TMDB for metadata, indexers, Deluge and so on) are off until you set them
up, in `.env` or under Settings → Outside services. A value set in `.env` wins and can't be
changed from the web UI.

### Optional containers

Each is added through `COMPOSE_FILE` in `.env`, for example
`COMPOSE_FILE=compose.yaml:compose.vpn.yaml:compose.soulseek.yaml`, and each needs the folders `.env.example`
lists for it:

- `compose.vpn.yaml`: a VPN (Gluetun, WireGuard or OpenVPN) beside Melete. Soulseek and the
  trailer downloader share its network; Melete's chosen services can go through its HTTP proxy
  (Settings → Outside services → Proxy), and Settings → Outside services → VPN shows how it is
  and starts, stops or restarts it through its control server, with a key of Melete's own from
  the roles file (`gluetun-roles.example.toml`). Melete has no Docker socket and never holds the
  VPN's own keys.
- `compose.soulseek.yaml`: slskd behind that VPN, for Soulseek searches and downloads.
  Melete's key for slskd's API needs the ReadWrite role and no more (`role=ReadWrite`, as this
  file sets it): enough to search and download, not to administer slskd. If you run slskd
  some other way, give Melete such a key.
- `compose.tunnel.yaml`: no container of its own, but Melete's own WireGuard tunnel for watch
  party guests outside the household, on one published UDP port (docs/REMOTE-ACCESS.md).
- `compose.tls.yaml`: no container of its own, but HTTPS served by Melete itself, with your
  certificate, so a proxy in front can pass connections through without reading them
  (docs/REMOTE-ACCESS.md, section 8).
- `compose.tls-acme.yaml`: the same HTTPS, with the certificate Melete gets and renews from
  Let's Encrypt itself (Outside services, Certificates) instead of a folder of your own.
- `compose.ai.yaml`: no container of its own, but Melete's image with the local AI (its own
  models, run on this server's CPU; docs/LOCAL-AI.md) in place of the plain one. The models
  aren't in the image: their files go in `models/` in the config folder, placed by hand until
  the project publishes them, and each is checked against its SHA-256 before it's loaded. Not
  together with `compose.build.yaml`.
- `compose.stems.yaml`: the stem separator (needs an NVIDIA GPU), for Auto DJ and sing-along.
- `compose.trailers.yaml`: the trailer downloader, behind `compose.vpn.yaml`'s VPN (it
  shares Gluetun's network and won't start without it), converting on an NVIDIA GPU. With
  `MELETE_SONG_YOUTUBE` on, it also fetches songs Soulseek can't give from YouTube.
- `compose.libretranslate.yaml`: a LibreTranslate of your own, for translating lyrics without
  sending them anywhere. It downloads its language models on first start (set which in `.env`).
- `compose.flaresolverr.yaml`: FlareSolverr, for trackers behind a browser check (Uindex).
  Indexers that need it are best left off the proxy: Cloudflare checks a
  VPN's exit addresses much harder. FlareSolverr is never handed a proxy with a login; one
  that shares the VPN container's network can be marked as already behind the VPN (Outside
  services → FlareSolverr), so indexers going through the proxy may still use it.

The separator and the trailer downloader are published with each release, as
`ghcr.io/virel0/melete:<version>-stems` and `:<version>-trailers`, so adding the file and its
folders and restarting is all it takes; `MELETE_STEMS_IMAGE` or `MELETE_TRAILERS_IMAGE` in
`.env` names another, such as one built from `stems/` or `trailers/`. The separator is large
(PyTorch with CUDA); its models are downloaded from their publishers on first start, never
shipped. Melete's image with the local AI is published the same way, as `:<version>-ai`;
`MELETE_AI_IMAGE` names another, such as one built with
`docker build --build-arg MELETE_FEATURES=local-ai -t melete:ai-dev .`.

`compose.nvidia.yaml` and `compose.vaapi.yaml` (install step 4) are added the same way: they add
no container, only give Melete the GPU. So is `compose.avatars.yaml`, a gallery of profile pictures (below).

### Profile pictures

Everyone can upload their own picture on Your account, or choose one from the gallery: Melete's
own pictures first, then a folder on the server you fill, if you add `compose.avatars.yaml`
and set `MELETE_AVATARS_DIR` in `.env`. That folder holds one subfolder per category, each with
PNG, JPEG or WebP pictures; Melete only reads it, and never fetches pictures from anywhere.

Community collections made for Jellyfin's jf-avatars fit as they are. For example, the one it
uses is laid out as `images/<category>/…`, so a copy of it is a gallery:

```
git clone --depth 1 https://github.com/kalibrado/js-avatars-images /path/to/avatar-collection
# then in .env: MELETE_AVATARS_DIR=/path/to/avatar-collection/images
```

Such collections aren't part of Melete and hold other people's artwork: they're for your
household's own use, and their makers' terms apply. A picture someone picks is copied into
Melete, so it stays when the folder changes.

### Other library folders

`compose.yaml` mounts four libraries: movies, shows, anime and music. To add one or drop one,
leave `compose.yaml` as it is and put the change in a file of your own beside it,
`compose.local.yaml` (git ignores it, so updates never conflict with it), added last to
`COMPOSE_FILE` in `.env`:

```sh
COMPOSE_FILE=compose.yaml:compose.local.yaml
```

```yaml
services:
  melete:
    environment:
      # A library more: its kind (and category), and where it's mounted in the container.
      MELETE_LIBRARY_KIDS: movies,kids:/media/kids
      # A library less.
      MELETE_LIBRARY_ANIME: !reset null
    volumes:
      - /path/to/kids:/media/kids:ro
```

A dropped library's folder is still mounted, because `compose.yaml` asks for its variable: set
it in `.env` to an empty folder of your own (`MELETE_ANIME_DIR=/path/to/empty`); Melete doesn't
read it. `!reset` needs Docker Compose 2.24 or later. `docker compose config` shows what the
files add up to.

### Running as another user

Melete runs as uid and gid 10001, its image's own user, unless `MELETE_USER` in `.env` names
another. Many libraries already belong to a user of their own, often uid 1000; instead of
changing the ownership of a large or network-mounted library, run Melete as that user:

```sh
MELETE_USER=1000:1000
```

Nothing in the image depends on uid 10001: it has no home folder to write to, and writes only to
the folders compose mounts. Melete's user, whichever it is, needs:

- to read the libraries (read on files, read and execute on folders), and to write to them once
  automation is on;
- to read and write the config and transcode folders;
- to read and write the folders of the optional containers (`.env.example` lists them). The
  stem separator and slskd run as the same user, so each can read what the other writes.

A share whose top folder gives nothing to others (mode `770`, or anything without read and
execute for "other") can't be read at all by a user outside its owner and group. The fix is to
run Melete as that owner, or as a user in that group (`MELETE_USER=10001:<the share's gid>`),
not to change the library's permissions.

### Turning on automation

Library mounts are read-only (`:ro`) in `compose.yaml`. Melete can search and decide with them
read-only, but importing needs write access: drop `:ro` from a library's mount and let
Melete's user write to that folder on the host. Until then, finished downloads wait on the
download server.

### Coming from Jellyfin

Point Melete's libraries at the same folders Jellyfin reads; the files stay as they are. Once
Melete has scanned and matched them, bring over what each person watched, where they stopped,
and their favourite movies and series, from the Jellyfin server while it still runs:

1. In Jellyfin, make an API key (Dashboard → API Keys) and put it in a file, for example
   `/config/jellyfin.key` inside Melete's container.
2. Create a Melete user for each person (`docker exec melete melete user add alice`).
3. Run a dry run, which writes nothing and says what it would do:

   ```sh
   docker exec melete melete import jellyfin http://192.168.1.10:8096 \
     --key-file /config/jellyfin.key \
     --user <jellyfin-user-id>=alice --skip-user <another-jellyfin-user-id>
   ```

   Every Jellyfin user has to be mapped to a Melete user with `--user` or left out with
   `--skip-user`; the first run lists them with their ids. The key can also come from
   `MELETE_IMPORT_JELLYFIN_KEY`, but never from the command line.
4. Read the report, then run the same command with `--apply`. Delete the key file, and the key
   in Jellyfin.

Titles are found by their TMDB id and episodes by their series' TMDB id with season and episode
numbers, never by name; what isn't found is listed and left. Nothing Melete already has goes
back: a watched file stays watched, a position further along stays, and running it twice
changes nothing more. Melete keeps favourite movies and series, not episodes. Music history
comes over separately, with `melete import aoide`.

## Backups and restore

Melete copies its database with SQLite itself, so a copy taken while it runs is whole. Copies
go in the data folder's `backups/`:

- one before any migration runs (startup stops if it can't be made); the last 5 are kept,
- one a day: the last 7 days' are kept, and one a week for 4 weeks before them,
- one whenever you run `docker exec melete melete backup`, kept until you remove it.

To go back to a copy, stop Melete first:

```sh
docker compose stop melete
docker compose run --rm melete melete restore            # lists the copies, newest first
docker compose run --rm melete melete restore <copy>     # checks it, keeps the current database, then replaces it
docker compose start melete
```

The backups hold everything in the database. The secrets in it (keys and passwords of outside
services set from the web UI, indexers' API keys, two-factor sign-in, and search results'
download links, which can carry an indexer's key or a tracker's passkey) are sealed with the
key in the data folder's `secrets.key`, which Melete makes at its first start and no backup
holds. Without that file, a backup gives none of them back:

- Back up `secrets.key` apart from the database copies, somewhere only you can read, and keep
  it for as long as you keep the copies.
- When Melete starts and the key is missing, or isn't the one the secrets were sealed with,
  it stops and says which secrets it can't read. Put the key back; or, with Melete stopped, run
  `docker compose run --rm melete melete secrets clear` to clear the services' secrets,
  indexers' keys, two-factor setups not yet confirmed and search results' links (then enter
  the secrets and keys again in Settings, and search again), and
  `docker compose run --rm melete melete user reset-password <name> --remove-second-factor`
  for each user whose two-factor sign-in it names.

On the first start of a version that seals secrets, Melete seals the ones the database kept
in plain text, then rewrites the database (`VACUUM`) and empties its write-ahead log, so the
old bytes don't linger in freed pages. It then seals the secrets in each copy already in
`backups/`, in place: the copy made just before that upgrade and the daily and weekly ones
before it. A copy it can't open is named in a warning, kept as it is, and tried again at the
next start. Copies of the data folder you made elsewhere before the upgrade still hold the
secrets in plain text: delete them, or keep them as safe as the server.

Sealing keeps the secrets from someone who can read the database or a backup without the key
file. It doesn't stop someone who can change the database. A setting's secret is bound to its
name and a two-factor secret to its user, so neither opens if moved to another; an indexer's
key, a download link and a guid are bound only to their column.

Secrets set in `.env` stay in `.env`, not in the database.

## Privacy

Melete sends nothing anywhere until you set a service up, and it never sends telemetry,
analytics or crash reports. Requests to outside services carry only what each service needs to
answer: no names, emails, account or repository links, and a User-Agent that names only Melete
and its version. Every service below is off by default; Settings → Outside services shows each one
with what leaves the server.

| Service | What it's for | What leaves the server |
|---|---|---|
| TMDB | Titles, posters, episode lists, ratings, cast | Titles to look up, TMDB ids, the metadata language, and the image files to fetch from its image server |
| TMDB trending and similar titles | Discovery rows, franchise gaps | Which chart, or a title's or collection's TMDB id; optionally posters of titles not in the library, fetched once and cached |
| MusicBrainz and the Cover Art Archive | Matching music, covers, music requests | Album and track names, the words of a music request search, and a release group's id for a cover; optionally covers of music not in the library that a search shows, fetched once by their release group's id and cached |
| Deezer | Finding music to request, the best known first | The words typed in a search, and Deezer's id for what someone asks for, to api.deezer.com; through the proxy only, with Deezer switched on under Proxy. Off unless `MELETE_DEEZER_SEARCH` is on; MusicBrainz is searched when it's off or Deezer doesn't answer |
| Deezer's image server | Covers and artists' pictures of music found on Deezer that isn't in the library, fetched once by the server and cached | Which picture, to dzcdn.net; through the proxy only, with Deezer switched on under Proxy. Off unless `MELETE_DEEZER_PICTURES` is on |
| Deezer, then Apple's iTunes search | Covers for albums in the library that have none of their own and none from the Cover Art Archive (looked up in the background) | The album's artist and title, once per album (again after 90 days when neither had one), to api.deezer.com, and to itunes.apple.com only when Deezer has none; the cover is fetched once from that service's image server and kept. Off unless `MELETE_COVERS_BY_NAME` is on; turned off, nothing more is asked and covers already found stay |
| Open Library | Finding books and audiobooks to request | The title and author typed in a search, to openlibrary.org; the works found are kept with their editions' ISBNs. Off unless `MELETE_OPEN_LIBRARY` is on |
| Open Library | Which series the library's books are in (looked up in the background) | The title, first author and ISBN of each book whose own file names no series, once per book (again after 90 days when it had none), to openlibrary.org. Off unless `MELETE_OPEN_LIBRARY` and `MELETE_OPEN_LIBRARY_SERIES` are on; turned off, nothing more is asked and series already found stay |
| MangaUpdates | Finding manga to request; a series' volume count, whether it's complete, and its coloured edition | The words typed in a search, and the id of a series asked for (its page read once a week at most), to api.mangaupdates.com. Off unless `MELETE_MANGAUPDATES` is on |
| Wikidata and Wikimedia Commons | Artists' portraits in music searches and for the library's artists (looked up in the background), with their author and licence | An artist's Wikidata item id (found through its MusicBrainz id, sent to MusicBrainz) and its image's file name, once per artist; the portrait is fetched once and cached |
| ListenBrainz | Songs for each person from what they've played (For You) | MusicBrainz ids only: the recordings and artists each person played most in the last 90 days, and those found from them; no name, account or play count. Off unless `MELETE_LISTENBRAINZ` is on |
| LRCLIB | Synced lyrics | Each track's title, artist, album and length, once per track |
| LibreTranslate | Translating lyrics, and music titles and names into English | The lines of each song translated, and, with title translation on (`MELETE_TITLE_TRANSLATION`), each title or name in a script other than Latin, once, to the server you set (you can run your own) |
| OpenSubtitles | Missing subtitles | A video's OpenSubtitles hash (from its size and first and last 64 KB), its TMDB or IMDb id, season and episode, and the language; nothing about who asked |
| A styled subtitles feed you choose (AnimeTosho-style JSON; none built in) | Styled (ASS) subtitles and their fonts for anime episodes that have none, only when an admin asks | The series' title and the episode's number, the ids of the releases found, and the attachments downloaded, to the address you enter and the public hosts its answers name for attachments (never an address on your own network); that address's operator sees them and the server's address. Off while `MELETE_STYLED_SUBTITLES_FEED` is empty; nothing runs on a schedule, and subtitles already fetched stay until removed |
| GitHub (Helicon's releases) | The local AI's model files, downloaded when an admin presses Download on the Local AI page | A request for each file's public name in the one Helicon release this version names; GitHub sees the server's address and which files. Off unless `MELETE_LOCAL_AI_DOWNLOAD` is on; can go through the proxy |
| OpenRouter (AI) | Finding titles by describing them | The words typed for that search, with the request that providers not keep or train on it |
| OpenID Connect | Signing in through your own identity provider | Melete's client id and secret and the sign-in code; only the `openid` scope is asked for |
| Indexers (Prowlarr feeds, Torznab, built-in public-tracker presets) | Searching for releases | The title, ids, season and episode searched for, or a book's author and title, and periodic RSS requests; EBookBay and the Internet Archive are also asked for the pages of the few closest results |
| FlareSolverr | Trackers behind Cloudflare's browser check | The tracker page to fetch, to your FlareSolverr |
| Deluge on a download server, and its SFTP | Downloading and copying home | Torrents to grab; SFTP signs in with a pinned host key, so the password goes to no other server |
| YouTube, through the VPN (trailer downloads) | A title's trailer, downloaded once | The trailer's YouTube video id, chosen from TMDB's list of the title's videos (which TMDB is asked for by its TMDB id), sent only through the VPN |
| slskd (Soulseek) | Music searches and downloads | Search words (artist and album, or a song), sent by slskd to the Soulseek network under its account. Melete never connects to peers |
| Import lists (TMDB, IMDb, Rotten Tomatoes) | Adding titles to the wanted list | Which chart or list to read |
| ipify and Mullvad's DNS check, for **Check for leaks** on the VPN page | Whether what goes through the proxy leaves by the VPN | Only when an admin presses it: requests to api.ipify.org and api6.ipify.org, through the proxy and directly, and to a made-up name under dnsleak.am.i.mullvad.net through the proxy. Each sees the address it's asked from |
| Let's Encrypt, and deSEC for the DNS challenge | Melete's own HTTPS certificate | The domain's names, to both; the challenge's values and the deSEC token, to deSEC; an email address, to Let's Encrypt, only when you set one. The domain ends up in public certificate logs, as every certificate's does. Off until a domain is set |
| Your webhook and mail server, for alerts | Telling admins about a library, the VPN, an indexer or the download server in trouble | The alert's words, with the names of the library or indexer concerned; no address or key. Off until one is set |
| Radarr, Sonarr, Lidarr, Prowlarr imports | Bringing over lists, profiles and indexers | Run by an admin; the API key given is used for that import (Prowlarr's is kept for its feeds) |
| The old Jellyfin server, during `melete import aoide --jellyfin` | Playlists' artwork chosen from Jellyfin items | Run by an admin; each artwork item's id, with the API key given for that run in Jellyfin's `Authorization` header. Direct, never through the proxy; nothing is kept |
| The old Jellyfin server, during `melete import jellyfin` | Each person's watched marks, positions and favourites | Run by an admin; a request for the server's users and, for each user mapped, their movies, series and episodes, with the API key given for that run in Jellyfin's `Authorization` header. Direct, never through the proxy; nothing is kept |

Every address in Melete's code, and what turns each on, is in
[`docs/OUTSIDE-ADDRESSES.md`](docs/OUTSIDE-ADDRESSES.md), which a test keeps complete. What Melete
promises, what holds it to that, and how to check it yourself is in
[`docs/PROMISES.md`](docs/PROMISES.md).

Peer-to-peer traffic happens only on the download server or in slskd. The web UI loads nothing from
outside Melete.

**What Melete stores**, all in its data folder (`/config`) and transcode folder (`/transcode`):

- The SQLite database: users (passwords hashed with Argon2id; session tokens and API keys stored
  only as SHA-256 hashes), watch progress, play history, likes, playlists, requests, the wanted
  lists, download history, release decisions, diagnostics reports apps send about themselves
  (anything in them that looks like a secret is removed before it's kept), settings, the addresses
  the firewall allows, and the keys and passwords of outside services set from the web UI,
  indexers' API keys, two-factor secrets and search results' download links, sealed (AES-256-GCM)
  with the key in `secrets.key`.
- `secrets.key`: the key those secrets are sealed with, readable by Melete's user alone.
- Caches: artwork, fetched subtitles, seek-bar previews and motion covers.
- Database backups in `backups/`.
- Converted segments and offline copies in the transcode folder. An offline copy is deleted 7
  days after its last download, or when the person who asked deletes it.

Melete writes to the libraries only once automation is on, and then only what it imports
(files, tags, covers and `.lrc` lyrics it placed) and the trash of replaced files.

## Checking a release

A release is a container image on GitHub's container registry, built by this repository's CI
from a `v*` tag, never on a personal machine. Each release page gives every image's full
digest as a line ready to paste into `.env` (`MELETE_IMAGE=…@sha256:…`, and the same for
`MELETE_STEMS_IMAGE`, `MELETE_TRAILERS_IMAGE` and `MELETE_AI_IMAGE`), and carries Melete's image as an OCI
archive, with its SHA-256 in `SHA256SUMS`. Each image has a signed build-provenance attestation.

Pull by digest, so the image can't change under you:

```sh
docker pull ghcr.io/virel0/melete:0.17.0@sha256:<digest>
```

Check that the image was built by this repository's release workflow (needs the GitHub CLI):

```sh
gh attestation verify oci://ghcr.io/virel0/melete:0.17.0@sha256:<digest> --owner Virel0
```

To use the archive instead, check it against the release's checksums, then load it:

```sh
sha256sum --check SHA256SUMS
docker load --input melete-0.17.0.oci.tar
```

When the release has a `SHA256SUMS.asc`, the checksums are signed with the project's release
key: `gpg --verify SHA256SUMS.asc SHA256SUMS`.

## Contributing and security

The image also holds Pieria, a media reader that is off by default: see
[Checking Pieria with Melete](docs/PIERIA.md).

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for the layout, the checks and the rules. Report
security problems privately, as [`SECURITY.md`](SECURITY.md) explains.

## License

GPL-3.0-or-later. See [`LICENSE`](LICENSE).

The anime filler data in [`data/fillerlists/`](data/fillerlists/README.md) is FillerLists'
and its sources', under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), shipped
unchanged.
