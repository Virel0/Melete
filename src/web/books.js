// The Books page (#/books): what the books and comics libraries hold that you may read, in the
// shape the reader apps get (GET /books/library), with your place in each (GET /books/progress).
// First what you're reading, what's next in your series, books by authors you've read, and each
// series of books as a collection; then everything, a comic series as one tile, to search, sort and filter as Movies and Shows are.
// What's shown is kept in the address, so Back and a reload return to it. book-shelf.js works
// out what goes where; a title's tile opens its own page (book-title.js), which uses the tiles
// here, and a volume's the web reader (book-reader.js).

import { api, h, number, plural, show } from "/web/lib.js";
import { art } from "/web/cards.js";
import { bookSeries, byAuthorsRead, collectionOf, countOf, narrowed, nextUp, readingOf, titlesOf } from "/web/book-shelf.js";
import { comicNumber } from "/web/book-volumes.js";
import { drawnArt } from "/web/drawn-art.js";
import { emptyState, failed, placeholders, unlessEmpty } from "/web/page-parts.js";
import { folded } from "/web/places.js";

// Titles drawn at a time.
const PAGE_SIZE = 100;
const KINDS = [
  ["", "Everything"],
  ["book", "Books"],
  ["manga", "Comics and manga"],
];
const SHOWS = [
  ["", "All"],
  ["unread", "Not started"],
  ["reading", "Reading"],
  ["read", "Read"],
];
const SORTS = [
  ["title", "Title"],
  ["author", "Author"],
  ["newest", "Newest here"],
  ["read", "Last read"],
];
const known = (choices, key) => (choices.some(([k]) => k === key) ? key : choices[0][0]);

// The cover of { path, title }, the title drawn when it has none; `share` (0 to 1) is how much
// is read, as a bar on it.
export function coverOf(entry, share = 0) {
  const cover = art(`/${entry.path}cover.jpg`, entry.title);
  // The library doesn't say which editions have a cover: one that won't load is the title drawn.
  const img = cover.querySelector("img");
  img?.addEventListener("error", () => img.replaceWith(drawnArt(entry.title, { named: true })), { once: true });
  if (share > 0) {
    cover.classList.add("with-progress");
    const bar = h("span", { class: "tile-progress", "aria-hidden": "true" }, h("span", {}));
    // Through the style object: the page's policy refuses style attributes.
    bar.firstChild.style.setProperty("width", `${Math.round(share * 100)}%`);
    cover.append(bar);
  }
  return cover;
}

// A tile: the cover, and under it the name and a line of details.
function tile(href, entry, share, details) {
  return h(
    "li",
    {},
    h(
      "a",
      { class: "card", href },
      coverOf(entry, share),
      h(
        "span",
        { class: "card-line" },
        h("span", { class: "title clip", title: entry.title }, entry.title),
        details.filter(Boolean).map((text) => h("span", { class: "meta clip" }, h("span", { class: "visually-hidden" }, ", "), text)),
      ),
    ),
  );
}

// A title's tile, which opens its page: a book and its author, a comic series and how many of
// its volumes are read. In a collection a book has its `place` there instead of its author.
export function titleTile(title, places, place = null) {
  const [first] = title.entries;
  const share = title.entries.length > 1 ? title.read / title.entries.length : (places.get(first.id)?.totalProgression ?? 0);
  return tile(`#/books/title/${first.id}`, { ...first, title: title.name }, share, [place ?? (title.kind === "manga" ? null : title.author), countOf(title, places)]);
}

// A series of books' tile, which opens the page with all of them.
function collectionTile(series, places) {
  const all = collectionOf(series, places);
  const [first] = all.entries;
  return tile(`#/books/collection/${first.id}`, { ...first, title: all.name }, all.read / all.entries.length, [
    all.author,
    `${plural(all.entries.length, "book", "books")}${all.read ? `, ${all.read} read` : ""}`,
  ]);
}

// One edition's tile, which opens the reader where you are in it. A comic goes by its series,
// its number beside it: its own title is often only "Volume 03".
function editionTile(entry, places) {
  const comic = entry.kind === "manga";
  const far = places.get(entry.id)?.totalProgression ?? 0;
  const read = far > 0 ? `${Math.round(far * 100)}% read` : null;
  return tile(`#/books/${entry.id}`, comic ? { ...entry, title: entry.series } : entry, far, [comic ? comicNumber(entry.number) : entry.author, read]);
}

export function tileShelf(name, tiles) {
  return h("section", { class: "book-shelf", "aria-label": name }, h("h2", {}, name), h("ul", { class: "grid shelf" }, tiles));
}

// The page's heading, with asking for a book and, for whoever may, adding a file.
function heading(allowed) {
  return h(
    "div",
    { class: "books-head" },
    h("h1", {}, "Books"),
    h(
      "div",
      { class: "row-actions" },
      h("a", { class: "button quiet", href: "#/requests/ask?kind=book" }, "Ask for a book"),
      allowed ? h("a", { class: "button quiet", href: "#/books/add" }, "Add a file") : null,
    ),
  );
}

// Everything, as tiles, under the search, sort and filters that narrow it.
function everything(titles, places, params, current) {
  const v = {
    q: params.get("q") ?? "",
    kind: known(KINDS, params.get("kind")),
    show: known(SHOWS, params.get("show")),
    sort: known(SORTS, params.get("sort")),
    // How many were shown before leaving, so Back returns to the same place in a long list.
    shown: Math.max(PAGE_SIZE, Number(params.get("shown")) || 0),
  };
  const count = h("p", { class: "status", "aria-live": "polite" });
  const grid = h("ul", { class: "grid" });
  const more = h("div", { class: "more" });
  const pick = (id, name, choices, key) => {
    const select = h("select", { id }, choices.map(([k, label]) => h("option", { value: k, selected: k === v[key] }, label)));
    select.addEventListener("change", () => {
      v[key] = select.value;
      again();
    });
    return { select, box: h("div", {}, h("label", { for: id }, name), select) };
  };
  const both = new Set(titles.map((t) => t.kind)).size > 1;
  if (!both) v.kind = "";
  const kind = pick("books-kind", "Show", KINDS, "kind");
  const state = pick("books-show", "Read or not", SHOWS, "show");
  const sort = pick("books-sort", "Sort by", SORTS, "sort");
  const search = h("input", { id: "books-search", type: "search", value: v.q, autocomplete: "off", spellcheck: "false" });
  let typing;
  search.addEventListener("input", () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!current() || search.value.trim() === v.q) return;
      v.q = search.value.trim();
      again();
    }, 300);
  });

  function again() {
    v.shown = PAGE_SIZE;
    draw();
  }

  function clear() {
    v.q = v.kind = v.show = "";
    search.value = kind.select.value = state.select.value = "";
    again();
    search.focus();
  }

  function draw() {
    const next = new URLSearchParams();
    for (const key of ["q", "kind", "show"]) if (v[key]) next.set(key, v[key]);
    if (v.sort !== "title") next.set("sort", v.sort);
    if (v.shown > PAGE_SIZE) next.set("shown", v.shown);
    history.replaceState(history.state, "", `#/books${next.toString() ? `?${next}` : ""}`);
    const found = narrowed(titles, { ...v, fold: folded });
    const drawn = found.slice(0, v.shown);
    grid.replaceChildren(...drawn.map((t) => titleTile(t, places)));
    const asked = Boolean(v.q || v.kind || v.show);
    count.textContent = found.length ? `${plural(found.length, "title", "titles")}${asked ? " shown" : ""}.` : `Nothing matches${v.q ? ` “${v.q}”` : ""}.`;
    const left = found.length - drawn.length;
    const button = !found.length
      ? h("button", { type: "button", class: "quiet", onclick: clear }, "Clear search and filters")
      : left > 0
        ? h("button", { type: "button", class: "quiet", onclick: () => ((v.shown += PAGE_SIZE), draw(), grid.children[drawn.length]?.querySelector("a").focus()) }, `Show more (${number.format(left)} left)`)
        : null;
    more.replaceChildren(...(button ? [button] : []));
  }

  draw();
  return h(
    "section",
    { class: "everything book-shelf", "aria-labelledby": "everything-head" },
    h("h2", { id: "everything-head" }, both ? "All books and comics" : titles[0].kind === "manga" ? "All comics and manga" : "All books"),
    h(
      "div",
      { class: "toolbar" },
      h("div", {}, h("label", { for: "books-search" }, "Search titles and authors"), search),
      sort.box,
      both ? kind.box : null,
      state.box,
    ),
    count,
    grid,
    more,
  );
}

export async function booksPage({ params = new URLSearchParams(), current }) {
  show("Books", h("h1", {}, "Books"), placeholders("books", { kind: "cards" }));
  let library, progress, adding;
  try {
    [library, progress, adding] = await Promise.all([api("/books/library"), api("/books/progress"), api("/books/uploads")]);
  } catch (err) {
    if (!current()) return;
    if (err.status) return show("Books", h("h1", {}, "Books"), failed("the books", err, () => booksPage({ params, current })));
    throw err;
  }
  if (!current()) return;
  if (!library.length) {
    return show("Books", heading(adding.allowed), emptyState("No books or comics you may read are in a library yet."));
  }
  const places = new Map(progress.map((p) => [p.edition, p]));
  const titles = titlesOf(library, places);
  const byId = new Map(library.map((e) => [e.id, e]));
  const started = progress.map((p) => byId.get(p.edition)).filter((e) => e && readingOf(e, places) === "reading");
  const next = nextUp(library, places);
  const collections = bookSeries(library);
  const suggested = byAuthorsRead(titles, new Set([...started, ...next].map((e) => e.id)));
  show(
    "Books",
    heading(adding.allowed),
    unlessEmpty(started, (list) => tileShelf("Continue reading", list.map((e) => editionTile(e, places)))),
    unlessEmpty(next, (list) => tileShelf("Next in your series", list.map((e) => editionTile(e, places)))),
    unlessEmpty(suggested, (list) => tileShelf("More by authors you've read", list.map((t) => titleTile(t, places)))),
    unlessEmpty(collections, (list) => tileShelf("Collections", list.map((s) => collectionTile(s, places)))),
    everything(titles, places, params, current),
  );
}
