# Every outside address Melete's code knows

Melete contacts nothing until the setting in the last column is on, or an admin presses the button
it names. `tests/outside_addresses.rs` reads the code and fails when an address in it isn't in this
table, or one in the table is no longer in the code. What each service is sent is in the
[README's Privacy section](../README.md#privacy).

`*.` stands for any name under that domain.

| Address | Whose | Contacted when |
|---|---|---|
| `api.themoviedb.org` | TMDB | `MELETE_TMDB_TOKEN` is set |
| `image.tmdb.org` | TMDB's pictures | `MELETE_TMDB_TOKEN` is set |
| `musicbrainz.org` | MusicBrainz | `MELETE_MUSICBRAINZ` is on |
| `coverartarchive.org` | Cover Art Archive | `MELETE_MUSICBRAINZ` is on |
| `archive.org`, `*.archive.org` | The Internet Archive, where the covers of the Cover Art Archive and Open Library are kept; as an indexer, its search and its torrent files | As those two, or an admin adds that indexer |
| `api.listenbrainz.org`, `labs.api.listenbrainz.org` | ListenBrainz | `MELETE_LISTENBRAINZ` is on |
| `www.wikidata.org`, `commons.wikimedia.org`, `upload.wikimedia.org`, `thumb.wikimedia.org` | Wikidata and Wikimedia Commons | `MELETE_ARTIST_PORTRAITS` is on |
| `api.deezer.com` | Deezer | `MELETE_DEEZER_SEARCH`, `MELETE_DEEZER_PICTURES` or `MELETE_COVERS_BY_NAME` is on |
| `cdn-images.dzcdn.net`, `*.dzcdn.net` | Deezer's pictures | `MELETE_DEEZER_PICTURES` or `MELETE_COVERS_BY_NAME` is on |
| `itunes.apple.com`, `*.mzstatic.com` | Apple's iTunes search and its pictures | `MELETE_COVERS_BY_NAME` is on |
| `openlibrary.org`, `covers.openlibrary.org` | Open Library | `MELETE_OPEN_LIBRARY` is on |
| `api.mangaupdates.com` | MangaUpdates | `MELETE_MANGAUPDATES` is on |
| `lrclib.net` | LRCLIB | `MELETE_LYRICS` is `lrclib` |
| `api.opensubtitles.com`, `www.opensubtitles.com` | OpenSubtitles, and its files | `MELETE_OPENSUBTITLES_KEY` is set |
| `openrouter.ai` | OpenRouter | `MELETE_OPENROUTER_KEY` is set and `MELETE_OPENROUTER` isn't off |
| `github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com` | GitHub, for the local AI's model files | `MELETE_LOCAL_AI_DOWNLOAD` is on and an admin presses Download |
| `caching.graphql.imdb.com` | IMDb | An admin adds an IMDb import list |
| `www.rottentomatoes.com` | Rotten Tomatoes | An admin adds a Rotten Tomatoes import list |
| `apibay.org`, `nyaa.si`, `uindex.org`, `animetosho.org` | Public trackers | An admin adds that indexer (AnimeTosho's has closed and can't be added any more) |
| `ebb.la`, `audiobookbay.lu` | EBookBay; its server has its sister site's certificate, so it's asked under that name | An admin adds that indexer |
| `acme-v02.api.letsencrypt.org`, `acme-staging-v02.api.letsencrypt.org` | Let's Encrypt | `MELETE_ACME_DOMAIN` is set |
| `desec.io`, `ns1.desec.io`, `ns2.desec.org` | deSEC | `MELETE_ACME_DESEC_TOKEN` is set |
| `api.ipify.org`, `api6.ipify.org` | ipify | An admin presses **Test** for the proxy or **Check for leaks** |
| `*.dnsleak.am.i.mullvad.net` | Mullvad | An admin presses **Check for leaks** |

## Addresses an admin enters

These aren't in the code, so no list can name them: Deluge and the download server, slskd,
FlareSolverr, LibreTranslate, Torznab indexers and Prowlarr, Radarr, Sonarr, Lidarr and Jellyfin
while importing from them, a styled subtitles feed, an OpenID Connect provider, a webhook and a mail
server for alerts, a proxy, and the VPN's control address. Some lead to others: a tracker's download
link, or a subtitles feed's attachments, may be on another host, never one on the local network
unless the service itself is.

An admin can turn on Melete's own firewall, which lets it connect only to the addresses they allow.
Those another address leads to are listed there once they've been refused.

## Not Melete itself

- The trailer downloader and the stem separator are containers of their own, off unless added. The
  trailer downloader fetches from YouTube, only through the VPN.
- Deluge, on the download server, contacts the trackers and peers of the torrents it's given; for
  results from The Pirate Bay, which name no tracker, Melete adds five public ones to the link.
- slskd contacts the Soulseek network.
- Names are looked up by the DNS server the container is given.
