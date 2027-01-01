// The search bar in the header, a click, Ctrl+K (⌘K on a Mac) or / away anywhere: typing finds
// pages and settings (places.js), films, shows, people, music and books in the library, what the
// user may see of them (find-library.js), and, while discovery is on, films and shows that aren't
// in it. Whatever fits what's typed best comes first, whichever it is; last, "See all results"
// opens the search page for it (search.js). While the box is
// empty it offers this browser's recent searches (palette-recent.js), with Clear. It also drives
// the music player (Pause, Next track, Shuffle… while something is queued; music-keys.js) and
// opens playlists by name. It's a modal dialog: focus goes into it and stays there, Escape
// closes it, and focus goes back to where it was. Arrow keys move through the results, Enter
// opens one.

import { SignedOut, api, h } from "/web/lib.js";
import { clearSearches, recentSearches, rememberSearch } from "/web/palette-recent.js";
import { musicCommands } from "/web/music-keys.js";
import { musicAi, musicAskHref } from "/web/music-ask.js";
import { closeness, findPlaces, placesFor, settingPlaces } from "/web/places.js";
import { librarySearch } from "/web/find-library.js";

// How many places are listed, and how many of each kind of thing in the library.
const PLACES = 8;
const EACH = 4;

const SHORTCUTS = [
  ["Up", "Down", "move"],
  ["Enter", null, "open"],
  ["Esc", null, "close"],
];

let dialog = null;

// Sets the palette up once signed in; `me` decides whether admin places are listed.
export function installPalette(me, opener) {
  dialog?.remove();
  // What the palette's parts share: its places, its parts, and what's shown and chosen.
  const pal = {
    places: placesFor(me.is_admin),
    admin: me.is_admin,
    services: null,
    ...paletteParts(me),
    shown: [],
    active: 0,
    returnTo: null,
    asking: 0,
    titles: [],
    // Films and shows that aren't in the library, while discovery is on.
    elsewhere: [],
    typing: undefined,
    // Whether the arrows have chosen a result, which then stays chosen as more come in.
    moved: false,
    library: librarySearch(),
  };
  const { input, results, said, keys } = pal;
  dialog = h(
    "dialog",
    { class: "palette", "aria-labelledby": "palette-label" },
    h("label", { for: "palette-input", id: "palette-label" }, "Search everything"),
    input,
    results,
    said,
    keys,
  );
  document.body.append(dialog);
  listen(pal);
  const open = () => openPalette(pal);
  opener.onclick = open;
  return open;
}

// The box to type in, the results list, what's said about them, and the keys to use.
function paletteParts(me) {
  const input = h("input", {
    id: "palette-input",
    type: "text",
    role: "combobox",
    "aria-expanded": "true",
    "aria-controls": "palette-results",
    "aria-autocomplete": "list",
    autocomplete: "off",
    spellcheck: "false",
    placeholder: me.is_admin ? "Films, shows, music, books, people, settings" : "Films, shows, music, books, people, pages",
  });
  const results = h("ul", { id: "palette-results", role: "listbox", "aria-label": "Results" });
  const said = h("p", { class: "visually-hidden", role: "status" });
  const keys = h(
    "ul",
    { class: "palette-keys", "aria-label": "Keys" },
    SHORTCUTS.map(([a, b, what]) => h("li", {}, h("kbd", {}, a), b ? [" ", h("kbd", {}, b)] : null, ` ${what}`)),
  );
  return { input, results, said, keys };
}

// Closes the palette and goes to the place or title chosen; for a title, or all the results,
// what was typed is kept as a recent search. A recent search chosen is typed again instead;
// Clear forgets them.
function go(item, pal) {
  if (item.recent) {
    pal.input.value = item.recent;
    pal.input.dispatchEvent(new Event("input"));
    return;
  }
  if (item.clear) {
    clearSearches();
    pal.said.textContent = "Recent searches cleared";
    draw(pal);
    return;
  }
  // A player command does its thing where you are.
  if (item.run) {
    dialog.close();
    item.run();
    return;
  }
  if (pal.titles.includes(item) || pal.elsewhere.includes(item) || item.kind === "Search") rememberSearch(pal.input.value);
  dialog.close();
  if (location.hash === item.href) dispatchEvent(new HashChangeEvent("hashchange"));
  else location.hash = item.href;
}

// Marks the result the arrows are on, for the eye and for screen readers.
function mark(pal) {
  const { input, results } = pal;
  [...results.children].forEach((li, i) => li.setAttribute("aria-selected", String(i === pal.active)));
  const current = results.children[pal.active];
  if (current) {
    input.setAttribute("aria-activedescendant", current.id);
    current.scrollIntoView({ block: "nearest" });
  } else input.removeAttribute("aria-activedescendant");
}

// What fits what's typed, closest first: places and what the library has together, then what
// it hasn't.
function draw(pal) {
  const { input, results, said } = pal;
  const q = input.value.trim();
  const chosen = pal.moved ? pal.shown[pal.active] : null;
  // The player's commands, as things stand now (Pause while playing, Play while paused).
  const places = [...pal.places, ...musicCommands()];
  const here = q ? [...findPlaces(places, q).slice(0, PLACES), ...pal.titles].sort((a, b) => b.score - a.score) : places.slice(0, 8);
  // Last, the search page for what's typed: every title the library has called that, and
  // those it hasn't to ask for.
  const typed = q;
  const all = typed ? [{ name: `See all results for “${typed}”`, href: `#/search?${new URLSearchParams({ q: typed })}`, kind: "Search" }] : [];
  // And, while AI features are on, songs from the library for what's typed as a description.
  if (pal.ai && typed.length >= 3) all.push({ name: `Ask for music like “${typed}”`, href: musicAskHref(typed), kind: "Listen" });
  const recent = q ? [] : recentSearches().map((r) => ({ name: r, kind: "Recent search", recent: r }));
  if (recent.length) recent.push({ name: "Clear recent searches", kind: "Recent", clear: true });
  pal.shown = [...recent, ...here, ...pal.elsewhere, ...all];
  const kept = chosen ? pal.shown.findIndex((p) => p.name === chosen.name && p.href === chosen.href) : -1;
  pal.active = kept >= 0 ? kept : Math.min(pal.active, Math.max(0, pal.shown.length - 1));
  results.replaceChildren(
    ...pal.shown.map((item, i) =>
      h(
        "li",
        { id: `palette-option-${i}`, role: "option", onclick: () => go(item, pal), onmousemove: () => { if (pal.active !== i) { pal.active = i; pal.moved = true; mark(pal); } } },
        h("span", { class: "palette-name" }, item.name, item.detail || item.of ? h("span", { class: "palette-of" }, ` ${item.detail ?? item.of}`) : null),
        h("span", { class: "palette-kind" }, item.kind),
      ),
    ),
  );
  if (!pal.shown.length) results.append(h("li", { class: "palette-empty", role: "presentation" }, `Nothing called “${input.value.trim()}”.`));
  said.textContent = pal.shown.length ? `${pal.shown.length} results` : "No results";
  mark(pal);
}

// What the library has for what's typed, and TMDB's films and shows it hasn't, asked for once
// typing pauses.
function findTitles(pal) {
  clearTimeout(pal.typing);
  const q = pal.input.value.trim();
  const mine = ++pal.asking;
  pal.titles = [];
  pal.elsewhere = [];
  if (q.length < 2) return;
  const stale = () => mine !== pal.asking || !dialog.open;
  pal.typing = setTimeout(async () => {
    try {
      const groups = await pal.library(q, EACH);
      if (stale()) return;
      pal.titles = groups.flatMap((g) => g.items.slice(0, EACH));
      draw(pal);
      const found = await notHere(pal, q);
      if (stale() || !found.length) return;
      pal.elsewhere = found;
      draw(pal);
    } catch (err) {
      if (err instanceof SignedOut || stale()) return;
      pal.said.textContent = `Couldn't search the library: ${err.message}`;
    }
  }, 250);
}

// Films and shows on TMDB that aren't in the library, while discovery is on; each opens the
// search page for it, where it can be asked for.
async function notHere(pal, q) {
  pal.discovery ??= api("/discover/status").then((s) => s.on, () => false);
  if (!(await pal.discovery)) return [];
  const found = await Promise.all(["movie", "series"].map((kind) => api(`/discover/search?${new URLSearchParams({ q, kind })}`).catch(() => [])));
  return found
    .flatMap((items) => items.filter((d) => d.state !== "playable").slice(0, EACH))
    .map((d) => ({
      name: d.year ? `${d.title} (${d.year})` : d.title,
      href: `#/search?${new URLSearchParams({ q: d.title })}`,
      kind: d.kind === "movie" ? "Movie, not here yet" : "Series, not here yet",
      // TMDB finds titles by their other names too: those fit loosest, but they do.
      score: Math.max(1, closeness(d.title, q)),
    }))
    .sort((a, b) => b.score - a.score)
    .slice(0, EACH);
}

// Typing, the arrows and Enter in the box; a click outside it and closing it.
function listen(pal) {
  const { input } = pal;
  input.addEventListener("input", () => {
    pal.active = 0;
    pal.moved = false;
    findTitles(pal);
    draw(pal);
  });
  input.addEventListener("keydown", (event) => {
    const { shown } = pal;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!shown.length) return;
      pal.moved = true;
      pal.active = (pal.active + (event.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length;
      mark(pal);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (shown[pal.active]) go(shown[pal.active], pal);
    }
  });
  // A click on the backdrop (outside the box) closes it, as Escape does.
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close();
  });
  dialog.addEventListener("close", () => pal.returnTo?.focus?.());
}

// Each outside service, feature and setting, by its name: asked for the first time the palette
// opens, again next time if that failed.
function addSettings(pal) {
  return settingPlaces().then(
    (all) => {
      pal.places.push(...all);
      if (dialog.open) draw(pal);
    },
    () => (pal.services = null),
  );
}

// Opens the palette empty, remembering where focus was to give it back on closing.
function openPalette(pal) {
  if (dialog.open) return;
  pal.returnTo = document.activeElement;
  pal.input.value = "";
  pal.titles = [];
  pal.elsewhere = [];
  pal.moved = false;
  // Read afresh each time it opens: what's few is asked for once and matched here.
  pal.library = librarySearch();
  pal.discovery = null;
  musicAi().then((on) => (pal.ai = on));
  if (pal.admin) pal.services ??= addSettings(pal);
  pal.active = 0;
  draw(pal);
  dialog.showModal();
  pal.input.focus();
}

// Ctrl+K or ⌘K anywhere, and / when not typing into something.
export function paletteKeys(open) {
  document.addEventListener("keydown", (event) => {
    if (!open()) return;
    const typing = event.target.closest?.("input, textarea, select, [contenteditable]");
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      open()();
    } else if (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      open()();
    }
  });
}
