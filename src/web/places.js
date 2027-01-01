// The places Melete's search finds: its pages, the areas and pages admins have, and every setting
// by the name on it; and how closely a name fits what's typed, which orders whatever's found, be
// it a page, a film or a song.

import { api } from "/web/lib.js";
import { serviceHref } from "/web/services.js";

// Where everyone can go. `words` are other names people may type for the same place.
const PAGES = [
  { name: "Home", href: "#/", kind: "Page" },
  { name: "Movies", href: "#/movies", kind: "Page" },
  { name: "Shows", href: "#/shows", kind: "Page", words: "series tv" },
  { name: "Anime", href: "#/anime", kind: "Page", words: "series japanese animation" },
  { name: "My List", href: "#/favourites", kind: "Page", words: "favourites watchlist" },
  { name: "Search", href: "#/search", kind: "Page", words: "find titles movies shows not in the library" },
  { name: "Listen", href: "#/music", kind: "Page", words: "music home" },
  { name: "Albums", href: "#/music/albums", kind: "Listen", words: "music records" },
  { name: "Artists", href: "#/music/artists", kind: "Listen", words: "music bands" },
  { name: "Songs", href: "#/music/songs", kind: "Listen", words: "music tracks" },
  { name: "Genres", href: "#/music/genres", kind: "Listen", words: "music styles" },
  { name: "Radio", href: "#/music/radio", kind: "Listen", words: "music station infinity similar" },
  { name: "Liked songs", href: "#/music/liked", kind: "Listen", words: "music likes favourites hearts" },
  { name: "Playlists", href: "#/music/playlists", kind: "Listen", words: "music aoide" },
  { name: "Your stats", href: "#/stats", kind: "Page", words: "statistics time watched read listened played history anime movies shows books music genres" },
  { name: "Your Replay", href: "#/replay", kind: "Page", words: "year recap wrapped review story" },
  { name: "Calendar", href: "#/calendar", kind: "Page", words: "upcoming coming soon air dates releases schedule" },
  { name: "Add a book file", href: "#/books/add", kind: "Page", words: "upload epub pdf cbz cbr cb7 comic manga volume import" },
  { name: "Ask for something", href: "#/requests/ask", kind: "Requests", words: "request add new find book audiobook manga comic movie series album" },
  { name: "Your requests", href: "#/requests/mine", kind: "Requests" },
  { name: "Playlist imports", href: "#/requests/imports", kind: "Requests", words: "spotify m3u" },
  { name: "Your account", href: "#/settings/account", kind: "Setting", words: "password sessions sign out devices" },
  { name: "Change your password", href: "#/settings/account", kind: "Setting" },
  { name: "Sign in a device with a code", href: "#/settings/device", kind: "Setting", words: "quick connect tv" },
  { name: "API keys", href: "#/settings/account", kind: "Setting", words: "token" },
  { name: "My devices", href: "#/settings/account", kind: "Setting", words: "wireguard tunnel vpn away from home phone add device config" },
];

// Admins' areas, pages and settings, by the names on them.
const ADMIN = [
  { name: "System status", href: "#/admin/system/status", kind: "Manage", words: "admin overview health problems every service dashboard disk space free" },
  { name: "Tasks", href: "#/admin/system/tasks", kind: "Manage", words: "background jobs run now scan schedule" },
  { name: "Backups", href: "#/admin/system/backups", kind: "Manage", words: "database copies restore" },
  { name: "Features", href: "#/admin/system/features", kind: "Manage", words: "library scans schedule intros credits skip seek-bar previews trickplay offline copies auto dj make room transcoding conversions at once" },
  { name: "AI", href: "#/admin/system/ai", kind: "Manage", words: "local ai openrouter models search by description mixes mood picks featured for you sound subtitles speech translation" },
  { name: "Downloading", href: "#/admin/system/downloading", kind: "Manage", words: "deluge download server seedbox sftp torrents" },
  { name: "Movies: library", href: "#/admin/movies/library", kind: "Manage", words: "radarr posters table missing downloading cutoff monitored" },
  { name: "Series: library", href: "#/admin/series/library", kind: "Manage", words: "sonarr shows posters table missing episodes" },
  { name: "Anime: library", href: "#/admin/anime/library", kind: "Manage", words: "sonarr japanese animation posters table missing" },
  { name: "Music: library", href: "#/admin/music/library", kind: "Manage", words: "lidarr artists albums missing" },
  { name: "Movies: missing", href: "#/admin/movies/missing", kind: "Manage", words: "radarr wanted search all missing" },
  { name: "Movies: cutoff unmet", href: "#/admin/movies/cutoff", kind: "Manage", words: "upgrades quality below cutoff search" },
  { name: "Movies: history", href: "#/admin/movies/history", kind: "Manage", words: "grabbed imported failed events activity" },
  { name: "Movies: calendar", href: "#/admin/movies/calendar", kind: "Manage", words: "release dates cinema digital disc" },
  { name: "Movies: taken off the list", href: "#/admin/movies/removed", kind: "Manage", words: "removed allow back add again" },
  { name: "Movies: import lists", href: "#/admin/movies/sources", kind: "Manage", words: "tmdb imdb rotten tomatoes radarr import" },
  { name: "Movies: quality profiles", href: "#/admin/movies/profiles", kind: "Manage", words: "custom formats" },
  { name: "Series: missing", href: "#/admin/series/missing", kind: "Manage", words: "sonarr missing episodes search" },
  { name: "Series: taken off the list", href: "#/admin/series/removed", kind: "Manage", words: "removed allow back add again" },
  { name: "Series: import lists", href: "#/admin/series/sources", kind: "Manage", words: "sonarr import" },
  { name: "Series: quality profiles", href: "#/admin/series/profiles", kind: "Manage", words: "custom formats" },
  { name: "Anime", href: "#/admin/anime", kind: "Manage", words: "japanese animation sonarr" },
  { name: "Anime: missing", href: "#/admin/anime/missing", kind: "Manage", words: "missing episodes search" },
  { name: "Anime: quality profiles", href: "#/admin/anime/profiles", kind: "Manage", words: "anime custom formats" },
  { name: "Music: missing", href: "#/admin/music/missing", kind: "Manage", words: "lidarr wanted artists albums" },
  { name: "Music: wanted songs", href: "#/admin/music/songs", kind: "Manage", words: "soulseek slskd" },
  { name: "Music: taken off the list", href: "#/admin/music/removed", kind: "Manage", words: "removed artists albums allow back add again" },
  { name: "Music: needs a match", href: "#/admin/music/match", kind: "Manage", words: "musicbrainz unmatched release matching albums" },
  { name: "Music: profiles", href: "#/admin/music/profiles", kind: "Manage", words: "lidarr flac lossless quality import" },
  { name: "Movies: requests to decide", href: "#/admin/movies/decide", kind: "Manage", words: "approve decline waiting" },
  { name: "Series: requests to decide", href: "#/admin/series/decide", kind: "Manage", words: "approve decline waiting" },
  { name: "Anime: requests to decide", href: "#/admin/anime/decide", kind: "Manage", words: "approve decline waiting" },
  { name: "Music: requests to decide", href: "#/admin/music/decide", kind: "Manage", words: "approve decline waiting" },
  { name: "Movies: custom formats", href: "#/admin/movies/formats", kind: "Manage", words: "scores conditions radarr" },
  { name: "Series: custom formats", href: "#/admin/series/formats", kind: "Manage", words: "scores conditions sonarr" },
  { name: "How files are handled", href: "#/admin/movies/files", kind: "Manage", words: "rename move media management trash" },
  { name: "Movies: add new", href: "#/admin/movies/add", kind: "Manage", words: "add search tmdb radarr import" },
  { name: "Series: add new", href: "#/admin/series/add", kind: "Manage", words: "add search tmdb sonarr import" },
  { name: "Anime: add new", href: "#/admin/anime/add", kind: "Manage", words: "add search tmdb sonarr import" },
  { name: "Music: add new", href: "#/admin/music/add", kind: "Manage", words: "add search musicbrainz artist album lidarr import" },
  { name: "Movies: needs a match", href: "#/admin/movies/match", kind: "Manage", words: "unmatched tmdb matching" },
  { name: "Series: needs a match", href: "#/admin/series/match", kind: "Manage", words: "unmatched tmdb matching" },
  { name: "Anime: needs a match", href: "#/admin/anime/match", kind: "Manage", words: "unmatched tmdb matching" },
  { name: "Followed artists", href: "#/admin/music/following", kind: "Manage", words: "new albums following" },
  { name: "Queue", href: "#/admin/movies/activity", kind: "Manage", words: "downloads deluge download server seedbox activity" },
  { name: "Indexers", href: "#/admin/indexers/list", kind: "Manage", words: "trackers torznab test rename turn off remove" },
  { name: "Add an indexer", href: "#/admin/indexers/add", kind: "Manage", words: "public trackers pirate bay nyaa uindex torznab jackett own custom" },
  { name: "Import indexers from Prowlarr", href: "#/admin/indexers/add", kind: "Manage" },
  { name: "Soulseek", href: "#/admin/indexers/soulseek", kind: "Manage", words: "slskd shares songs albums" },
  { name: "RSS syncs", href: "#/admin/indexers/activity", kind: "Manage", words: "sync now" },
  { name: "Blocklist", href: "#/admin/indexers/blocklist", kind: "Manage", words: "blocked releases never grab" },
  { name: "Try a release name", href: "#/admin/indexers/try", kind: "Manage", words: "parse release quality profile evaluate test name" },
  { name: "Requests to decide", href: "#/admin/requests/decide", kind: "Manage", words: "approve decline" },
  { name: "Where requests go", href: "#/admin/requests/settings", kind: "Manage", words: "defaults library" },
  { name: "Approved at once", href: "#/admin/system/at-once", kind: "Manage", words: "auto approve requests automatically skip approval go straight through" },
  { name: "Users", href: "#/admin/system/users", kind: "Manage", words: "accounts reset password admin api keys scopes" },
  { name: "Libraries", href: "#/admin/system/libraries", kind: "Manage", words: "scan folders rescan title folder" },
  { name: "Outside services", href: "#/admin/system/services", kind: "Manage", words: "tmdb musicbrainz flaresolverr openrouter identity provider oidc lyrics alerts webhook email https proxy protocol wireguard tunnel" },
  { name: "Alerts", href: "#/admin/system/services", kind: "Manage", words: "webhook email ntfy gotify discord home assistant notify library down not responding" },
  { name: "Matching titles by hand", href: "#/admin/system/matching", kind: "Manage", words: "unmatched tmdb fix" },
  { name: "Searches and downloads", href: "#/admin/system/activity", kind: "Manage", words: "activity progress importing" },
  { name: "Firewall", href: "#/admin/system/firewall", kind: "Manage", words: "outgoing traffic requests network privacy leaves sent allowed addresses block" },
  { name: "Tunnel", href: "#/admin/system/tunnel", kind: "Manage", words: "wireguard peers devices guests connected remove" },
  { name: "Trash", href: "#/admin/system/trash", kind: "Manage", words: "put back restore upgrades" },
  { name: "Diagnostics", href: "#/admin/system/diagnostics", kind: "Manage", words: "reports logs errors" },
];

// Letters and digits as they're compared: lower case, accents gone, anything else a space.
export function folded(text) {
  return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/['’`]/g, "").replace(/[^\p{L}\p{N}]+/gu, " ").trim();
}

// How closely `name` (or the `other` words people may know it by) fits what's typed: 6 for the
// same name, 5 when it starts with it, 4 when a word in it does, 3 when it's in it anywhere, 2
// when each word typed starts one of its words, 1 when the other words are needed too, 0 for no
// match. A leading "the" or "a" doesn't count.
export function closeness(name, typed, other = "") {
  const q = folded(typed);
  if (!q) return 0;
  const own = folded(name);
  const bare = own.replace(/^(the|an?) (?=.)/, "");
  if (own === q || bare === q) return 6;
  if (own.startsWith(q) || bare.startsWith(q)) return 5;
  if (` ${own}`.includes(` ${q}`)) return 4;
  if (own.includes(q) || own.replaceAll(" ", "").includes(q.replaceAll(" ", ""))) return 3;
  const words = q.split(" ");
  const all = (text) => words.every((w) => ` ${text}`.includes(` ${w}`));
  if (all(own)) return 2;
  return other && all(`${own} ${folded(other)}`) ? 1 : 0;
}

// The places someone can go: everyone's pages, and admins' own.
export const placesFor = (admin) => (admin ? [...PAGES, ...ADMIN] : [...PAGES]);

// Every outside service and feature, and each setting on their pages, by the names there.
export async function settingPlaces() {
  const all = await api("/settings/services");
  return all.flatMap((s) => {
    const href = serviceHref(s);
    const service = { name: s.name, href, kind: "Manage", words: `${s.group} ${s.purpose}` };
    // A setting is known by its own name and by whose it is ("trash days", "tmdb language").
    const settings = s.fields
      .filter((f) => f.label && f.label !== s.name)
      .map((f) => ({ name: f.label, of: s.name, href, kind: "Setting", words: `${s.name} settings` }));
    return [service, ...settings];
  });
}

// The places that fit what's typed, closest first, each with its `score`; one address and name
// is listed once.
export function findPlaces(places, typed) {
  const seen = new Set();
  return places
    .map((p) => ({ ...p, score: closeness(p.name, typed, p.words) }))
    .filter((p) => p.score > 0)
    .sort((a, b) => b.score - a.score)
    .filter((p) => {
      const key = `${p.href} ${p.name}`;
      return !seen.has(key) && seen.add(key);
    });
}
