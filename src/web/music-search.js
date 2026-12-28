// Finding music to request: on Deezer while an admin has that on, which puts the best known
// first, and on MusicBrainz otherwise or when Deezer doesn't answer; the server says which
// answered. MusicBrainz has things Deezer doesn't, so it can always be searched instead.
// What Deezer found has its own id and none of MusicBrainz's: it's asked for by that, and the
// server finds what it is on MusicBrainz.

import { SignedOut, announce, api, h } from "/web/lib.js";
import { ago } from "/web/manage-parts.js";

const KINDS = ["artist", "album", "song"];
// How often what's being looked up is read again while its list is open.
const AGAIN = 10_000;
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
export const asking = (c, words) => (c.deezer_id && c.kind !== "song" ? `${words} Finding it on MusicBrainz first, which can take a little while.` : words);

// What asking said when MusicBrainz didn't answer and Melete keeps looking it up; null when it
// became a request.
export const keptLooking = (asked) =>
  asked.state === "looking_up" ? `MusicBrainz isn't answering just now. Melete keeps looking ${asked.title} up there and asks for it once it answers; follow it under Your requests.` : null;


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

// What was asked for and is still being looked up, or was given up, above one's requests:
// `box`, and `draw` to read it again, which it does by itself while there's any. Whether
// there is is told to `any`.
export function lookingUp(ctx, any) {
  const list = h("ul", { class: "rows" });
  const box = h(
    "section",
    { class: "request-stage", "aria-labelledby": "stage-looking-up", hidden: true },
    h("h3", { id: "stage-looking-up" }, "Being looked up"),
    h("p", { class: "note" }, "MusicBrainz, which says which artist or album is meant, didn't answer when you asked. Melete keeps asking it, then makes your request."),
    list,
  );
  let timer = null;
  let rows = new Map();
  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(() => ctx.current() && draw().catch(() => {}), AGAIN);
  };
  const draw = async () => {
    // Read again whether this answers or not, while the page is open and any is listed.
    if (rows.size) later();
    const found = await api("/requests/looking-up");
    if (!ctx.current()) return clearTimeout(timer);
    if (found.length) later();
    else clearTimeout(timer);
    const same = found.length === rows.size && found.every((one, i) => [...rows.keys()][i] === one.id);
    // Rows stay where they are while the same ones are listed, so a button in use does too.
    if (!same) {
      rows = new Map(found.map((one) => [one.id, rows.get(one.id) ?? lookedUpRow(ctx, one, draw)]));
      list.replaceChildren(...[...rows.values()].map((row) => row.el));
    }
    for (const one of found) rows.get(one.id).say(one);
    box.hidden = found.length === 0;
    any(found.length > 0);
  };
  return { box, draw };
}

function lookedUpRow(ctx, one, draw) {
  const said = h("span", { class: "note", role: "status" });
  const back = h("button", { type: "button", class: "quiet", "aria-label": `Take back ${one.title}` }, "Take back");
  back.addEventListener("click", async () => {
    back.disabled = true;
    try {
      await api(`/requests/looking-up/${one.id}`, { method: "DELETE" });
      announce(`Took back ${one.title}.`);
      await draw();
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      back.disabled = false;
    }
  });
  const how = h("p", { class: "note" });
  const say = (now) => {
    how.textContent =
      now.state === "given_up"
        ? `Not asked for: ${now.why}.`
        : `You asked ${ago(now.asked_at).replace(/^now$/, "just now")}; MusicBrainz has been asked ${now.tries === 1 ? "once" : `${now.tries} times`}.`;
  };
  const by = one.artist ? ` by ${one.artist}` : "";
  return { el: h("li", {}, h("div", {}, h("strong", {}, one.title), by, how), h("div", { class: "row-actions" }, back, said)), say };
}
