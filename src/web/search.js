// Search: everything that fits what's typed, in one place. What the library has comes first
// (films and shows as posters, people, music, books, collections), and Melete's own pages and
// settings among it, the groups in the order of how closely their best fits; then what isn't in
// the library, to ask for (search-outside.js). Searching here sends nothing out by itself while
// discovery is off. What's typed is kept in the page's address (#/search?q=…), so Back, a reload
// and the search bar's "See all results" open the same search. Before anything is typed, while
// discovery is on, what's trending this week (trending.js).

import { SignedOut, api, h, plural, show } from "/web/lib.js";
import { generation, signIn } from "/web/page-state.js";
import { art, titleCard } from "/web/cards.js";
import { coverOf } from "/web/books.js";
import { failed, placeholders } from "/web/page-parts.js";
import { librarySearch } from "/web/find-library.js";
import { outsideSearch } from "/web/search-outside.js";
import { findPlaces, placesFor, settingPlaces } from "/web/places.js";
import { trendingSection } from "/web/trending.js";

// How many of each kind the library shows at most, and how many pages and settings.
const LIBRARY_LIMIT = 24;
const PLACES = 12;

const signedOut = () => signIn("Your session ended. Sign in again.");

export async function searchPage(params, gen, { admin = false } = {}) {
  const v = {
    gen,
    q: (params.get("q") ?? "").trim(),
    asking: 0,
    discovery: false,
    places: placesFor(admin),
    library: librarySearch(),
    input: h("input", { id: "search-words", type: "search", autocomplete: "off", spellcheck: "false", maxlength: 200 }),
    said: h("p", { class: "status", role: "status" }),
    // What's shown before anything is typed.
    start: h("div", { class: "search-start" }),
    here: h("div", { class: "search-here" }),
  };
  v.outside = outsideSearch({ signedOut, current: () => v.gen === generation });
  v.input.value = v.q;
  const box = h(
    "form",
    { class: "toolbar search-everything", role: "search", novalidate: true },
    h("div", {}, h("label", { for: "search-words" }, admin ? "Films, shows, music, books, people, pages and settings" : "Films, shows, music, books, people and pages"), v.input),
  );
  show(v.q ? `Search: ${v.q}` : "Search", h("h1", {}, "Search"), box, v.said, v.start, v.here, v.outside.box);
  const [discovery, settings] = await Promise.all([
    // Unknown is off: nothing goes out by itself.
    api("/discover/status").then((s) => s.on, (err) => (err instanceof SignedOut ? null : false)),
    // The pages are still found when the settings can't be read.
    admin ? settingPlaces().catch(() => []) : [],
  ]);
  if (gen !== generation) return;
  if (discovery === null) return signedOut();
  v.discovery = discovery;
  v.places.push(...settings);
  if (v.discovery) v.start.append(trendingSection({ signedOut }, { id: "search-trending", on: true }));
  listen(v, box);
  find(v);
}

// Typing searches once it pauses; Enter at once.
function listen(v, box) {
  let typing;
  const again = () => {
    clearTimeout(typing);
    const q = v.input.value.trim();
    if (v.gen !== generation || q === v.q) return;
    v.q = q;
    // The address says what's searched without adding history entries, so Back leaves the page.
    history.replaceState(history.state, "", q ? `#/search?${new URLSearchParams({ q })}` : "#/search");
    document.title = q ? `Search: ${q} – Melete` : "Search – Melete";
    find(v);
  };
  v.input.addEventListener("input", () => {
    clearTimeout(typing);
    typing = setTimeout(again, 400);
  });
  box.addEventListener("submit", (event) => {
    event.preventDefault();
    again();
  });
}

// Searches the library, Melete's pages and settings, and what's outside, for what's typed,
// replacing what's shown.
async function find(v) {
  const mine = ++v.asking;
  const stale = () => v.gen !== generation || mine !== v.asking;
  const { q } = v;
  v.start.hidden = Boolean(q);
  v.here.hidden = !q;
  v.outside.look(q, { now: v.discovery });
  if (!q) {
    v.said.textContent = "Type anything: it's looked for everywhere at once.";
    return;
  }
  v.said.textContent = "Searching…";
  const places = findPlaces(v.places, q).slice(0, PLACES);
  const found = places.length ? [{ key: "places", name: "Pages and settings", items: places, total: places.length, more: [] }] : [];
  v.here.replaceChildren(...found.map(groupOf), placeholders("the library", { kind: "cards", count: 6 }));
  let groups;
  try {
    groups = await v.library(q, LIBRARY_LIMIT);
  } catch (err) {
    if (err instanceof SignedOut) return signedOut();
    if (stale()) return;
    v.said.textContent = "";
    return v.here.replaceChildren(...found.map(groupOf), failed("what the library has", err, () => find(v)));
  }
  if (stale()) return;
  // The library's own first among groups that fit as closely.
  const all = [...groups, ...found].sort((a, b) => b.items[0].score - a.items[0].score);
  v.here.replaceChildren(
    ...(all.length ? all.map(groupOf) : [h("p", { class: "status" }, `Nothing here is called “${q}”.`)]),
  );
  const count = groups.reduce((n, g) => n + g.total, 0);
  v.said.textContent = `${count ? `${plural(count, "thing", "things")} in the library` : "Nothing in the library"}${places.length ? `, ${plural(places.length, "page or setting", "pages and settings")}` : ""}.`;
}

// A group of what was found: films and shows as posters, anything else a line each.
function groupOf(group) {
  const id = `search-${group.key}`;
  return h(
    "section",
    { class: "search-group", "aria-labelledby": id },
    h("h2", { id }, group.name),
    group.key === "titles"
      ? h("ul", { class: "grid" }, group.items.map((t) => titleCard(t.kind === "Movie" ? "movies" : "series", t.item)))
      : h("ul", { class: "found" }, group.items.map(line)),
    group.more.length ? h("p", { class: "note" }, group.more.map(([words, href], i) => [i ? " " : null, h("a", { href }, words)]), group.unsearched ? ` (${group.total} are called that).` : ` called that (${group.total} in all).`) : null,
  );
}

const SQUARE = ["Artist", "Album", "Song", "Playlist"];

// One thing found: its picture when its kind has them, its name, what tells it apart, its kind.
function line(item) {
  const pictured = !["Page", "Manage", "Setting", "Listen", "Requests"].includes(item.kind);
  const picture = item.title ? coverOf(item.title.entries[0]) : pictured ? art(item.picture, item.name) : null;
  if (SQUARE.includes(item.kind)) picture?.classList.add("square");
  if (item.kind === "Person" || item.kind === "Artist") picture?.classList.add("round");
  return h(
    "li",
    {},
    h(
      "a",
      { href: item.href, class: pictured ? null : "plain" },
      picture,
      h("span", { class: "found-words" }, h("span", { class: "found-name" }, item.name), h("span", { class: "note" }, [item.kind === "Manage" ? "Manage" : item.kind, item.detail ?? item.of].filter(Boolean).join(", "))),
    ),
  );
}
