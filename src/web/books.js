// The books shelf (#/books): what the books and comics libraries hold that you may read, in the
// shape the reader apps get (GET /books/library), with your place in each (GET /books/progress).
// Books you've started come first; then books, then comics and manga, each as poster tiles with
// their covers and your progress drawn on them. Each opens the web reader (book-reader.js).

import { api, h, show } from "/web/lib.js";
import { art } from "/web/cards.js";
import { comicNumber } from "/web/book-volumes.js";
import { drawnArt } from "/web/drawn-art.js";
import { emptyState, failed, placeholders, unlessEmpty } from "/web/page-parts.js";

// A tile: the cover (drawn from the title when there's none), the place reached as a bar on it,
// and one line under it with the title and its number or author.
function tile(entry, place) {
  const done = place ? Math.round(place.totalProgression * 100) : null;
  const detail = entry.kind === "manga" ? comicNumber(entry.number) : entry.author;
  const cover = art(`/${entry.path}cover.jpg`, entry.title);
  // The library doesn't say which editions have a cover: one that won't load is the title drawn.
  const img = cover.querySelector("img");
  img?.addEventListener("error", () => img.replaceWith(drawnArt(entry.title, { named: true })), { once: true });
  if (done !== null) {
    cover.classList.add("with-progress");
    const bar = h("span", { class: "tile-progress", "aria-hidden": "true" }, h("span", {}));
    // Through the style object: the page's policy refuses style attributes.
    bar.firstChild.style.setProperty("width", `${done}%`);
    cover.append(bar);
  }
  return h(
    "li",
    {},
    h(
      "a",
      { class: "card", href: `#/books/${entry.id}` },
      cover,
      h(
        "span",
        { class: "card-line" },
        h("span", { class: "title clip", title: entry.title }, entry.title),
        detail ? h("span", { class: "meta clip" }, h("span", { class: "visually-hidden" }, ", "), detail) : null,
        done !== null ? h("span", { class: "visually-hidden" }, `, ${done}% read`) : null,
      ),
    ),
  );
}

// A comic goes by its series, its number beside it: its own title is often only "Volume 03".
const named = (entry) => (entry.kind === "manga" ? { ...entry, title: entry.series } : entry);

function shelf(title, entries, places) {
  return h(
    "section",
    { class: "book-shelf", "aria-label": title },
    h("h2", {}, title),
    h("ul", { class: "grid" }, entries.map((e) => tile(named(e), places.get(e.id)))),
  );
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

export async function booksPage({ current }) {
  show("Books", h("h1", {}, "Books"), placeholders("books", { kind: "cards" }));
  let library, progress, adding;
  try {
    [library, progress, adding] = await Promise.all([api("/books/library"), api("/books/progress"), api("/books/uploads")]);
  } catch (err) {
    if (!current()) return;
    if (err.status) return show("Books", h("h1", {}, "Books"), failed("the books", err, () => booksPage({ current })));
    throw err;
  }
  if (!current()) return;
  if (!library.length) {
    return show("Books", heading(adding.allowed), emptyState("No books or comics you may read are in a library yet."));
  }
  const places = new Map(progress.map((p) => [p.edition, p]));
  const started = progress
    .filter((p) => p.totalProgression < 1)
    .map((p) => library.find((e) => e.id === p.edition))
    .filter(Boolean);
  show(
    "Books",
    heading(adding.allowed),
    unlessEmpty(started, (list) => shelf("Continue reading", list, places)),
    unlessEmpty(
      library.filter((e) => e.kind === "book"),
      (list) => shelf("Books", list, places),
    ),
    unlessEmpty(
      library.filter((e) => e.kind === "manga"),
      (list) => shelf("Comics and manga", list, places),
    ),
  );
}
