// Finding music to request: on Deezer while an admin has that on, which puts the best known
// first, and on MusicBrainz otherwise or when Deezer doesn't answer; the server says which
// answered. MusicBrainz has things Deezer doesn't, so it can always be searched instead.
// What Deezer found has its own id and none of MusicBrainz's: it's asked for by that, and the
// server finds what it is on MusicBrainz.

import { api, h } from "/web/lib.js";

const KINDS = ["artist", "album", "song"];
export const isMusic = (kind) => KINDS.includes(kind);

// Searches for `params` (kind, q, and artist): what was found, which service found it, and
// whether MusicBrainz is on, to be searched instead.
export async function searchMusic(params, { musicbrainz = false, signal } = {}) {
  if (musicbrainz) return { source: "MusicBrainz", results: await api(`/requests/search?${params}`, { signal }) };
  return api(`/requests/search/music?${params}`, { signal });
}

// What tells a result from the others on the page.
export const resultId = (c) => c.tmdb_id ?? c.mb_recording_id ?? c.mb_release_group_id ?? (c.deezer_id ? `deezer-${c.deezer_id}` : c.mb_artist_id);

// What a result is asked for by, as the request has it: Deezer's id, or its kind's own.
export function askedBy(c) {
  if (c.deezer_id) return { deezer_id: c.deezer_id };
  const ids = { movie: "tmdb_id", series: "tmdb_id", artist: "mb_artist_id", album: "mb_release_group_id", song: "mb_recording_id" };
  return { [ids[c.kind]]: c[ids[c.kind]] ?? undefined };
}

// While it's being asked for: an artist or album of Deezer's is found on MusicBrainz first.
export const asking = (c, words) => (c.deezer_id && c.kind !== "song" ? `${words} Finding it on MusicBrainz first, which can take half a minute.` : words);

// Under what was found on Deezer: MusicBrainz's instead, while it's on. `search` brings them,
// and Deezer's stay, with why, when it can't.
export function elsewhere(found, search) {
  if (found.source !== "Deezer") return "";
  const from = "From Deezer, the best known first.";
  if (!found.musicbrainz) return h("p", { class: "note" }, from);
  const said = h("span", { role: "status" });
  const button = h("button", { type: "button", class: "quiet" }, "Search MusicBrainz instead");
  button.addEventListener("click", async () => {
    button.disabled = true;
    said.textContent = " Searching MusicBrainz, which can take half a minute…";
    try {
      await search();
    } catch (err) {
      said.textContent = ` ${err.message}`;
    }
    button.disabled = false;
  });
  return h("p", { class: "note" }, from, " Not there? ", button, said);
}
