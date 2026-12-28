// Add new's search: results as you type, every kind the service has at once (artists, albums
// and songs for Music; movies; series), each group best first. A search starts once typing
// pauses; one in flight is cancelled when the words change, so at most one runs. Arrow keys
// move through the results' Add buttons and Enter opens one; Escape goes back to the words.
// Music is found on Deezer while that's on, and on MusicBrainz otherwise, or when Deezer doesn't
// answer or someone presses for it (music-search.js); what's said below of MusicBrainz's results
// goes for Deezer's too.
// While slskd is set up, Music also looks on Soulseek once typing has stopped, one search for
// songs and albums both; its songs join MusicBrainz's when they come, without holding them up,
// and MusicBrainz's albums its users share say so. Each list is then ranked by how close each is
// to the words (the server's `closeness`). Only the words leave the server, to TMDB,
// MusicBrainz or slskd; pictures of what isn't here are fetched later, by the server, only with
// discovery posters, covers of music not in the library or artists' portraits on (the last are
// looked up during the search: the artist's id, its Wikidata item and its image's file name).

import { group } from "/web/forms.js";
import { SignedOut, api, h, number, plural } from "/web/lib.js";
import { candidateRow } from "/web/manage-add-form.js";
import { elsewhere, resultId, searchMusic } from "/web/music-search.js";

// What each service searches for: [kind, the group's name].
const KINDS = {
  movies: [["movie", "Movies"]],
  series: [["series", "Series"]],
  anime: [["series", "Series"]],
  music: [
    ["artist", "Artists"],
    ["album", "Albums"],
    ["song", "Songs"],
  ],
};
// How long typing pauses before a search starts, and the fewest letters searched for.
const PAUSE_MS = 400;
const FEWEST = 2;
// Soulseek's search takes ten seconds or more and goes outside: it starts only once typing has
// stopped for longer, never for words half typed, and for at least this many letters.
const SEEK_PAUSE_MS = 1200;
const SEEK_FEWEST = 3;

export function findPart(page) {
  const music = page.key === "music";
  const q = h("input", { id: "add-q", type: "search", autocomplete: "off", spellcheck: "false", maxlength: 200, "aria-describedby": "add-said", "aria-controls": "add-results" });
  const said = h("p", { class: "status find-said", id: "add-said", role: "status" });
  const results = h("div", { class: "add-results", id: "add-results" });
  const search = h(
    "form",
    { class: "search-row", role: "search", novalidate: true },
    h("div", { class: "find-words" }, h("label", { for: "add-q" }, music ? "Artist, album or song" : "Title"), q),
  );
  // Whether slskd is set up, asked once: Soulseek is searched only then.
  const services = music ? api("/settings/services").catch(() => []) : Promise.resolve([]);
  const slskd = services.then((all) => all.some((s) => s.key === "slskd" && s.on));
  const v = { page, music, source: music ? "MusicBrainz" : "TMDB", musicbrainz: null, q, said, results, running: null, timer: null, words: "", shown: null, slskd, seek: null, seeking: false, seekTimer: null, rows: new WeakMap() };
  idle(v);
  q.addEventListener("input", () => {
    clearTimeout(v.timer);
    v.timer = setTimeout(() => find(v), PAUSE_MS);
    if (!music) return;
    clearTimeout(v.seekTimer);
    v.seekTimer = setTimeout(() => {
      v.seekTimer = null;
      seek(v);
    }, SEEK_PAUSE_MS);
  });
  search.addEventListener("submit", (event) => {
    event.preventDefault();
    v.musicbrainz = null;
    clearTimeout(v.timer);
    find(v, { again: true });
    if (!music) return;
    clearTimeout(v.seekTimer);
    v.seekTimer = null;
    seek(v);
  });
  q.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") {
      const first = results.querySelector(".find-add");
      if (first) {
        event.preventDefault();
        first.focus();
      }
    }
  });
  results.addEventListener("keydown", (event) => move(v, event));
  const goes = h("span", {}, v.source);
  services.then((all) => {
    if (!all.some((s) => s.key === "deezer_search" && s.on)) return;
    v.source = "Deezer";
    goes.textContent = "Deezer (and to MusicBrainz when Deezer doesn't answer)";
  });
  return group(
    "Add new",
    h("p", { class: "note" }, "Results appear as you type. Only the words you search for go to ", goes, `${music ? ", and to Soulseek once you stop typing when slskd is set up: its songs join the others when they come, albums its users share say so, and each list is ranked by how close each is to the words" : ""}${music ? "; covers of music not here come from the Cover Art Archive or Deezer, and artists' pictures from Wikimedia Commons or Deezer, only when those are on under Outside services" : "; posters of titles not here come from TMDB only when that is on under Outside services"}. Adding one puts it on the wanted list at once, as an approved request.`),
    search,
    said,
    results,
  );
}

// Up and down through the results' Add buttons; Escape back to the words.
function move(v, event) {
  if (event.key === "Escape" && event.target.classList.contains("find-add")) {
    event.preventDefault();
    v.q.focus();
    return;
  }
  if (!["ArrowDown", "ArrowUp"].includes(event.key) || !event.target.classList.contains("find-add")) return;
  event.preventDefault();
  const all = [...v.results.querySelectorAll(".find-add")];
  const at = all.indexOf(event.target) + (event.key === "ArrowDown" ? 1 : -1);
  if (at < 0) return v.q.focus();
  all[Math.min(at, all.length - 1)].focus();
}

function idle(v) {
  v.shown = null;
  v.said.textContent = `Type at least ${FEWEST} letters of a ${v.music ? "name or title" : "title"}.`;
  v.results.replaceChildren();
}

// Searches for the words unless they're what was searched last (or `again`), cancelling a
// search still running.
async function find(v, { again = false } = {}) {
  const words = v.q.value.trim();
  if (words === v.words && !again) return;
  v.running?.abort();
  v.running = null;
  v.words = words;
  if ([...words].length < FEWEST) return idle(v);
  const running = new AbortController();
  v.running = running;
  v.said.textContent = `Searching ${v.source} for “${words}”…`;
  v.results.setAttribute("aria-busy", "true");
  const kinds = KINDS[v.page.key];
  // Someone who pressed for MusicBrainz's results gets them for those words only.
  const musicbrainz = v.musicbrainz === words;
  if (musicbrainz) v.said.textContent = `Searching MusicBrainz for “${words}”…`;
  const { signal } = running;
  const asking = Promise.allSettled(
    kinds.map(([kind]) => {
      const params = new URLSearchParams({ kind, q: words });
      return v.music ? searchMusic(params, { musicbrainz, signal }) : api(`/requests/search?${params}`, { signal }).then((results) => ({ source: v.source, results }));
    }),
  );
  // Soulseek's search for the same words looks for the albums found among its folders.
  const before = v.asking;
  v.asking = { words, albums: asking.then((all) => all[kinds.findIndex(([kind]) => kind === "album")]?.value ?? null) };
  const answers = await asking;
  // With Soulseek searched too, each song says where it's from.
  const sourced = await v.slskd;
  if (running.signal.aborted || !v.page.ctx.current()) return;
  v.running = null;
  v.results.removeAttribute("aria-busy");
  const failed = answers.find((a) => a.status === "rejected")?.reason;
  if (failed instanceof SignedOut) return v.page.ctx.signedOut();
  // Pressed for and not answering: Deezer's results stay, with why.
  if (musicbrainz && v.shown?.words === words && answers.every((a) => a.status === "rejected")) {
    v.musicbrainz = null;
    v.asking = before;
    show(v);
    v.said.append(` ${failed.message}`);
    return;
  }
  let albumsFrom = null;
  let offered = false;
  const groups = kinds.map(([kind, name], i) => {
    const { source, results: found } = answers[i].status === "fulfilled" ? answers[i].value : { source: null, results: null };
    if (kind === "album") albumsFrom = source;
    if (answers[i].value?.musicbrainz) offered = true;
    return { kind, name, source, found: (kind === "song" || kind === "album") && sourced && found ? found.map((c) => ({ ...c, source })) : found };
  });
  v.shown = { words, groups, failed, albumsFrom, offered };
  show(v);
  pairAgain(v);
}

// Soulseek was asked about other albums than those shown now (Deezer's, and MusicBrainz's were
// pressed for since): it's asked again, about these.
function pairAgain(v) {
  const { words, albumsFrom } = v.shown;
  if (!albumsFrom || v.seek?.words !== words || !v.seek.albums || v.seek.from === albumsFrom) return;
  v.seek = null;
  seek(v);
}

// Looks on Soulseek for the words in the box, unless that's done or being done for them already:
// one search at a time, and an answer for words no longer in the box is dropped. MusicBrainz's
// albums for the words go with them to Melete, which says which Soulseek's users share; only
// the words go on to slskd.
async function seek(v) {
  const words = v.q.value.trim();
  if ([...words.replace(/\s/g, "")].length < SEEK_FEWEST || v.seeking) return;
  if (v.seek?.words === words && !v.seek.error) return;
  if (!(await v.slskd) || v.seeking || v.q.value.trim() !== words) return;
  const asked = { words, songs: null, albums: null, from: null, error: null };
  v.seek = asked;
  v.seeking = true;
  if (v.shown?.words === words) show(v);
  try {
    const found = v.asking?.words === words ? await v.asking.albums : null;
    asked.from = found?.source ?? null;
    const albums = (found?.results ?? []).filter((c) => c.artist).map((c) => ({ mb_release_group_id: String(resultId(c)), title: c.title, artist: c.artist }));
    const heard = await api("/requests/soulseek/candidates", { method: "POST", body: { q: words, albums } });
    asked.songs = heard.songs.map((c) => ({ ...c, source: "Soulseek" }));
    asked.albums = new Map(heard.albums.map((a) => [a.mb_release_group_id, a.detail]));
  } catch (err) {
    asked.error = err;
  }
  v.seeking = false;
  if (asked.error instanceof SignedOut) return v.page.ctx.signedOut();
  if (!v.page.ctx.current()) return;
  if (v.q.value.trim() !== words) {
    // The words changed meanwhile: the answer goes, and the new words are looked for unless
    // typing hasn't stopped yet (then its own pause does it).
    v.seek = null;
    if (v.seekTimer === null) seek(v);
    return;
  }
  if (v.shown?.words !== words) return;
  show(v);
  pairAgain(v);
}

// Closest to the words first, by the server's one measure for both sources; MusicBrainz's
// first when they're as close.
function ranked(found, heard) {
  return [...found, ...heard].sort((a, b) => b.closeness - a.closeness);
}

// What MusicBrainz found for the words, with Soulseek's songs among the songs once they came,
// and its albums ranked once Soulseek's users share any (no boost for being shared: being shared
// says nothing of what was typed).
function show(v) {
  const { words, groups, failed } = v.shown;
  const asked = v.seek?.words === words ? v.seek : null;
  const heard = asked?.songs ?? [];
  const shares = asked?.albums?.size ? asked.albums : null;
  const missed = groups.filter((g) => g.found === null).map((g) => g.name.toLowerCase());
  if (missed.length === groups.length && !heard.length) {
    trouble(v, failed);
    if (asked) v.said.append(` ${soulseekSaid(asked, 0)}`);
    return;
  }
  const mixed = groups.map((g) => (g.kind === "song" && heard.length ? { ...g, found: ranked(g.found ?? [], heard) } : g.kind === "album" && shares && g.found ? { ...g, found: ranked(g.found, []) } : g));
  const partly = missed.length ? ` ${missed.join(" and ")} couldn't be searched: ${failed?.message ?? ""}` : "";
  draw(v, words, mixed, partly, asked);
}

// How Soulseek's search for the words stands, after `total` results.
function soulseekSaid(asked, total) {
  if (asked.error) return `Soulseek couldn't be searched: ${asked.error.message}`;
  if (!asked.songs) return "Searching Soulseek for songs and albums too, which takes ten seconds or more…";
  if (!asked.songs.length && !asked.albums.size) return `Nothing on Soulseek${total ? "" : " either"}.`;
  return "";
}

// The results, a group per kind with what it found. A row stays the same element from one
// drawing to the next, so an open Add form and the keyboard's focus stay where they were.
function draw(v, words, groups, partly, asked) {
  const total = groups.reduce((n, g) => n + (g.found?.length ?? 0), 0);
  const fromSoulseek = asked?.songs?.length ?? 0;
  const shares = asked?.albums ?? new Map();
  const status = asked ? ` ${soulseekSaid(asked, total)}`.trimEnd() : "";
  const focused = document.activeElement;
  const parts = groups
    .filter((g) => g.found?.length)
    .map((g) =>
      h(
        "section",
        { class: "find-group", "aria-label": g.name },
        groups.length > 1 ? h("h3", {}, `${g.name} (${g.found.length})`) : null,
        g.kind === "song" && fromSoulseek ? h("p", { class: "note" }, "Ranked by how close each is to the words. Soulseek's are named as their files are; adding one wants it as a song by its title and artist, fetched from Soulseek.") : null,
        g.kind === "album" && shares.size ? h("p", { class: "note" }, "Ranked by how close each is to the words. Soulseek's users are counted for an album only when a whole folder is named as it; adding one wants it as before.") : null,
        h("ul", { class: "rows" }, g.found.map((c) => rowOf(v, c, g.kind === "album" ? shares.get(String(resultId(c))) : undefined))),
      ),
    );
  const from = [...new Set(groups.map((g) => g.source).filter(Boolean))];
  const instead = from.includes("Deezer") ? [elsewhere({ source: "Deezer", musicbrainz: v.shown.offered }, () => onMusicBrainz(v))] : [];
  if (!total) {
    v.said.textContent = `${from.join(" and ") || v.source} found nothing for “${words}”.${partly}${status}`;
    v.results.replaceChildren(h("p", { class: "note" }, "Try another spelling, or fewer words."), ...instead);
    return;
  }
  const some = [fromSoulseek ? `${number.format(fromSoulseek)} of them on Soulseek` : "", shares.size ? `${plural(shares.size, "album", "albums")} shared there` : ""].filter(Boolean).map((s) => `, ${s}`).join("");
  v.said.textContent = `${plural(total, "result", "results")} for “${words}”${some}. Arrow down to go through them.${partly}${status}`;
  v.results.replaceChildren(...parts, ...instead);
  if (focused !== document.activeElement && v.results.contains(focused)) focused.focus({ preventScroll: true });
}

// The words in the box looked for on MusicBrainz, though Deezer is on.
function onMusicBrainz(v) {
  v.musicbrainz = v.q.value.trim();
  v.q.focus();
  return find(v, { again: true });
}

// A result's row, made once; an album's says who shares it on Soulseek once that's known.
function rowOf(v, c, shared) {
  let row = v.rows.get(c);
  if (!row) {
    row = candidateRow(v.page, c);
    v.rows.set(c, row);
  }
  const note = row.querySelector(".find-shared");
  if (note) {
    note.textContent = shared ? `On Soulseek: ${shared.charAt(0).toLowerCase()}${shared.slice(1)}` : "";
    note.hidden = !shared;
  }
  return row;
}

// Why nothing could be searched: a service that's busy or off, or Melete out of reach; each
// with a way on.
function trouble(v, err) {
  const retry = h("button", { type: "button", class: "quiet", onclick: () => find(v, { again: true }) }, "Try again");
  if (err?.status === undefined) {
    v.said.textContent = "Melete can't be reached right now, so nothing was searched.";
    v.results.replaceChildren(h("p", { class: "note" }, "Check the connection; the search goes on as you type. ", retry));
  } else if (err.status === 502) {
    v.said.textContent = v.source === "Deezer" ? "Neither Deezer nor MusicBrainz answered." : `${v.source} is busy or didn't answer.`;
    v.results.replaceChildren(h("p", { class: "note" }, "Keep typing to search again, or ", retry));
  } else {
    v.said.textContent = err.message;
    v.results.replaceChildren(h("p", { class: "note" }, "How TMDB and MusicBrainz stand is under ", h("a", { href: "#/admin/system/services" }, "System, Outside services"), "."));
  }
}
