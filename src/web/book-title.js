// A book's or a comic series' own page (#/books/title/{edition}, any of its editions): its
// cover and facts, Read or Continue, and marking it read or not, for what you read before it was
// here. A comic lists its volumes, each with its own place and mark, and can be marked read up
// to one of them. Then the rest of a book's series, and more by the same author.
//
// Marking moves your place (PUT /books/read), so your devices follow; it isn't time spent
// reading, so your stats stay as they are, and the page says so.

import { SignedOut, announce, api, h, languageName, metaRow, number, plural, show } from "/web/lib.js";
import { alsoBy, bookSeries, collectionOf, countOf, openAt, readingOf, titlesOf } from "/web/book-shelf.js";
import { comicNumber } from "/web/book-volumes.js";
import { coverOf, tileShelf, titleTile } from "/web/books.js";
import { emptyState, failed, hold, placeholders, release, unlessEmpty } from "/web/page-parts.js";

// The most editions the server marks at once.
const MOST = 500;

const percent = (place) => `${Math.round(place.totalProgression * 100)}%`;
// A volume of a series as it's called there: its number or chapter, else its own title.
const calledIn = (entry) => comicNumber(entry.number) ?? entry.title;

export async function bookTitle(id, { current, signedOut }) {
  show("Books", h("h1", {}, "Books"), placeholders("this title", { kind: "lines" }));
  let library, progress;
  try {
    [library, progress] = await Promise.all([api("/books/library"), api("/books/progress")]);
  } catch (err) {
    if (!current()) return;
    if (err.status) return show("Books", h("h1", {}, "Books"), failed("this title", err, () => bookTitle(id, { current, signedOut })));
    throw err;
  }
  if (!current()) return;
  const v = { id, library, places: new Map(progress.map((p) => [p.edition, p])), signedOut };
  if (!library.some((e) => e.id === id)) {
    return show("Not found", h("h1", {}, "Not found"), emptyState("This title isn't in a library you may see any more.", { href: "#/books", label: "Go to Books" }));
  }
  draw(v);
}

// A series of books on its own page (#/books/collection/{edition}, any of its books'): each in
// order, with where you are in it.
export async function bookCollection(id, { current }) {
  show("Books", h("h1", {}, "Books"), placeholders("this collection", { kind: "cards" }));
  let library, progress;
  try {
    [library, progress] = await Promise.all([api("/books/library"), api("/books/progress")]);
  } catch (err) {
    if (!current()) return;
    if (err.status) return show("Books", h("h1", {}, "Books"), failed("this collection", err, () => bookCollection(id, { current })));
    throw err;
  }
  if (!current()) return;
  const series = bookSeries(library).find((s) => s.entries.some((e) => e.id === id));
  if (!series) {
    return show("Not found", h("h1", {}, "Not found"), emptyState("This collection isn't in a library you may see any more.", { href: "#/books", label: "Go to Books" }));
  }
  const places = new Map(progress.map((p) => [p.edition, p]));
  const all = collectionOf(series, places);
  const titles = titlesOf(library, places);
  const at = openAt(all, places);
  show(
    all.name,
    h("p", { class: "note" }, h("a", { href: "#/books" }, "All books and comics")),
    h("h1", {}, all.name),
    metaRow([all.author ? (all.author === "Several authors" ? all.author : `by ${all.author}`) : null, plural(all.entries.length, "book", "books"), all.read ? `${number.format(all.read)} read` : null]),
    at.going ? h("div", { class: "row-actions" }, h("a", { class: "button", href: `#/books/${at.entry.id}` }, `Continue ${at.entry.title}, ${percent(places.get(at.entry.id))} read`)) : null,
    h(
      "ul",
      { class: "grid book-collection" },
      all.entries.map((e) => titleTile(titles.find((t) => t.entries.includes(e)), places, comicNumber(e.number))),
    ),
  );
}

// The page as things stand; `said` is what was just done, `focus` the control that did it.
function draw(v, said = "", focus = null) {
  const titles = titlesOf(v.library, v.places);
  const title = titles.find((t) => t.entries.some((e) => e.id === v.id));
  const series = title.kind === "book" ? bookSeries(v.library).find((s) => s.entries.some((e) => e.id === v.id)) : null;
  const ofBook = (entry) => titles.find((t) => t.entries.includes(entry));
  const others = series ? series.entries.filter((e) => e.id !== v.id).map(ofBook) : [];
  const more = alsoBy(title, titles).filter((t) => !others.includes(t));
  const status = h("p", { class: "note", role: "status" }, said);
  show(
    title.name,
    h("p", { class: "note" }, h("a", { href: "#/books" }, "All books and comics")),
    header(v, title, series, status),
    title.entries.length > 1 ? volumes(v, title, status) : null,
    unlessEmpty(others, (list) => tileShelf(`The rest of ${series.name}`, list.map((t) => titleTile(t, v.places)))),
    unlessEmpty(more, (list) => tileShelf(`More by ${title.author}`, list.map((t) => titleTile(t, v.places)))),
  );
  if (focus) document.getElementById(focus)?.focus();
}

// Marks editions, then draws the page again as it now is.
async function mark(v, button, status, { entries, read, said }) {
  if (!hold(button)) return;
  status.classList.remove("error");
  status.textContent = "Saving…";
  try {
    for (let from = 0; from < entries.length; from += MOST) {
      const editions = entries.slice(from, from + MOST).map((e) => e.id);
      const places = await api("/books/read", { method: "PUT", body: { editions, read } });
      for (const p of places) v.places.set(p.edition, p);
    }
    if (!button.isConnected) return;
    draw(v, said, button.id);
    announce(said);
  } catch (err) {
    if (err instanceof SignedOut) return v.signedOut();
    status.classList.add("error");
    status.textContent = `That wasn't saved. ${err.message}`;
    release(button);
  }
}

function header(v, title, series, status) {
  const { places } = v;
  const [first] = title.entries;
  const comic = title.kind === "manga";
  const years = title.entries.map((e) => e.year).filter(Boolean);
  const [from, to] = [Math.min(...years), Math.max(...years)];
  const at = openAt(title, places);
  const which = title.entries.length > 1 ? ` ${calledIn(at.entry)}` : "";
  const place = places.get(at.entry.id);
  const languages = [...new Set(title.entries.map((e) => languageName(e.language)).filter(Boolean))];
  const facts = metaRow([
    title.author ? `by ${title.author}` : null,
    years.length ? (from === to ? String(from) : `${from} to ${to}`) : null,
    comic ? null : first.words ? plural(first.words, "word", "words") : null,
    comic && title.entries.length === 1 && first.pages ? plural(first.pages, "page", "pages") : null,
    languages.length ? languages.join(", ") : null,
    countOf(title, places),
  ]);
  const read = title.state === "read";
  const markAll = h("button", { type: "button", class: "quiet", id: "book-mark" }, read ? "Mark as not read" : title.entries.length > 1 ? "Mark all as read" : "Mark as read");
  markAll.addEventListener("click", () =>
    mark(v, markAll, status, { entries: title.entries, read: !read, said: read ? `“${title.name}” is marked as not read.` : `“${title.name}” is marked as read.` }),
  );
  const cover = coverOf({ ...first, title: title.name });
  cover.classList.add("poster");
  const position = series ? comicNumber(first.number) : null;
  return h(
    "div",
    { class: "title-head book-head" },
    cover,
    h(
      "div",
      { class: "facts" },
      h("h1", {}, title.name),
      facts,
      series ? h("p", {}, position ? `${position} of ` : "Part of ", h("a", { href: `#/books/collection/${series.entries[0].id}` }, series.name)) : null,
      h(
        "div",
        { class: "row-actions" },
        h("a", { class: "button", href: `#/books/${at.entry.id}` }, at.going ? `Continue${which}, ${percent(place)} read` : `${read ? "Read again" : "Read"}${which}`),
        markAll,
      ),
      status,
      h("p", { class: "note" }, "Marking changes your place on every device. It isn't counted as time spent reading."),
    ),
  );
}

// A series' volumes in order, each with its place and its own mark, and "read up to" for whoever
// is partway through a series they started elsewhere.
function volumes(v, title, status) {
  const { places } = v;
  const upTo = h("select", { id: "read-up-to" }, title.entries.map((e, n) => h("option", { value: String(n) }, calledIn(e))));
  const lastRead = title.entries.map((e) => readingOf(e, places)).lastIndexOf("read");
  upTo.value = String(Math.max(0, lastRead));
  const go = h("button", { type: "button", class: "quiet", id: "read-up-to-go" }, "Mark as read up to here");
  go.addEventListener("click", () => {
    const n = Number(upTo.value);
    mark(v, go, status, { entries: title.entries.slice(0, n + 1), read: true, said: `Read up to ${calledIn(title.entries[n])} of “${title.name}”.` });
  });
  return h(
    "section",
    { class: "book-volumes", "aria-labelledby": "volumes-head" },
    h("h2", { id: "volumes-head" }, `${number.format(title.entries.length)} here`),
    h("div", { class: "toolbar" }, h("div", {}, h("label", { for: "read-up-to" }, "I've read up to"), upTo), go),
    h("ul", { class: "rows" }, title.entries.map((e) => volume(v, title, e, status))),
  );
}

function volume(v, title, entry, status) {
  const state = readingOf(entry, v.places);
  const name = calledIn(entry);
  // Its own title only when it says more than its number and the series do.
  const own = entry.title === name || entry.title === title.name || /^(volume|vol\.?|chapter)\s*[\d.]+$/i.test(entry.title) ? null : entry.title;
  const read = state === "read";
  const button = h("button", { type: "button", class: "quiet", id: `mark-${entry.id}`, "aria-label": `${read ? "Mark as not read" : "Mark as read"}: ${name}` }, read ? "Mark as not read" : "Mark as read");
  button.addEventListener("click", () => mark(v, button, status, { entries: [entry], read: !read, said: `${name} is marked as ${read ? "not read" : "read"}.` }));
  return h(
    "li",
    { class: "pictured" },
    coverOf({ ...entry, title: name }, v.places.get(entry.id)?.totalProgression ?? 0),
    h(
      "div",
      {},
      h("a", { class: "title-link", href: `#/books/${entry.id}` }, name),
      metaRow([own, entry.year ? String(entry.year) : null, entry.pages ? plural(entry.pages, "page", "pages") : null, read ? "Read" : state === "reading" ? `${percent(v.places.get(entry.id))} read` : "Not started"]),
    ),
    h("div", { class: "row-actions" }, button),
  );
}
