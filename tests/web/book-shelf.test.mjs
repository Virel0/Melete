// What the Books pages work out from the library and your places in it
// (src/web/book-shelf.js). Run by tests/web_logic.rs: `node --test tests/web/book-shelf.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/book-shelf.js", import.meta.url), "utf8");
const { alsoBy, bookSeries, byAuthorsRead, collectionOf, countOf, narrowed, nextUp, openAt, readingOf, titlesOf } = await import(
  `data:text/javascript,${encodeURIComponent(source)}`
);

const book = (id, title, author, series = title, number = null) => ({
  kind: "book", id: String(id), title, series, number, author, authors: author ? [author] : [], library_id: 1,
});
const volume = (id, series, number, library_id = 2) => ({
  kind: "manga", id: String(id), title: `Volume ${number}`, series, number, author: "K. Mori", authors: ["K. Mori"], library_id,
});
const library = [
  volume(11, "Lantern Row", "1"),
  volume(12, "Lantern Row", "2"),
  volume(13, "Lantern Row", "c21"),
  volume(14, "Lantern Row", "1", 3),
  book(1, "The Low Tide", "A. Rowe", "Tides", "1"),
  book(2, "The High Tide", "A. Rowe", "Tides", "2"),
  book(3, "Salt Roads", "A. Rowe"),
  book(4, "Night Ferry", "B. Lund"),
  book(5, "Unsigned", null),
];
const placesOf = (far) => new Map(Object.entries(far).map(([id, [totalProgression, updated]]) => [id, { edition: id, totalProgression, updated }]));
const names = (titles) => titles.map((t) => t.name);

test("a comic's volumes are one title, the same series elsewhere another, and each book its own", () => {
  const titles = titlesOf(library, new Map());
  assert.deepEqual(names(titles), ["Lantern Row", "Lantern Row", "The Low Tide", "The High Tide", "Salt Roads", "Night Ferry", "Unsigned"]);
  assert.deepEqual(titles[0].entries.map((e) => e.id), ["11", "12", "13"]);
  assert.equal(countOf(titles[0], new Map()), "3 volumes and chapters");
  assert.equal(countOf(titles[4], new Map()), null);
});

test("a book is read once nearly through it, and back at its start isn't started", () => {
  const places = placesOf({ 1: [0.95, 5], 2: [0.4, 6], 3: [0, 7] });
  assert.deepEqual([1, 2, 3, 4].map((id) => readingOf(library.find((e) => e.id === String(id)), places)), ["read", "reading", "unread", "unread"]);
});

test("a series says how much is read, and opens where you are in it", () => {
  const partway = placesOf({ 11: [1, 5], 12: [0.5, 9] });
  const [lantern] = titlesOf(library, partway);
  assert.equal(lantern.state, "reading");
  assert.equal(countOf(lantern, partway), "1 of 3 volumes and chapters read");
  assert.deepEqual([openAt(lantern, partway).entry.id, openAt(lantern, partway).going], ["12", true]);

  const between = placesOf({ 11: [1, 5] });
  assert.deepEqual(openAt(titlesOf(library, between)[0], between), { entry: library[1], going: false });

  const all = placesOf({ 11: [1, 5], 12: [1, 6], 13: [1, 7] });
  assert.equal(countOf(titlesOf(library, all)[0], all), "All 3 read");
  assert.equal(openAt(titlesOf(library, all)[0], all).entry.id, "11");
});

test("the list narrows by words, kind and whether it's read, and sorts", () => {
  const places = placesOf({ 1: [1, 50], 4: [0.3, 90] });
  const titles = titlesOf(library, places);
  assert.deepEqual(names(narrowed(titles, { q: "rowe tide" })), ["The Low Tide", "The High Tide"]);
  assert.deepEqual(names(narrowed(titles, { q: "tides" })), ["The Low Tide", "The High Tide"], "by its series");
  assert.deepEqual(names(narrowed(titles, { kind: "manga" })), ["Lantern Row", "Lantern Row"]);
  assert.deepEqual(names(narrowed(titles, { show: "read" })), ["The Low Tide"]);
  assert.deepEqual(names(narrowed(titles, { show: "reading" })), ["Night Ferry"]);
  assert.deepEqual(names(narrowed(titles, { kind: "book", sort: "author" })), ["The Low Tide", "The High Tide", "Salt Roads", "Night Ferry", "Unsigned"]);
  assert.deepEqual(names(narrowed(titles, { sort: "read" })).slice(0, 2), ["Night Ferry", "The Low Tide"]);
  assert.equal(narrowed(titles, { sort: "newest" })[0].entries[0].id, "14");
});

test("next in a series is the first unread after the last one read, unless one is being read", () => {
  assert.deepEqual(bookSeries(library).map((s) => s.name), ["Tides"]);
  assert.deepEqual(nextUp(library, new Map()), []);
  const places = placesOf({ 11: [1, 5], 1: [1, 9] });
  assert.deepEqual(nextUp(library, places).map((e) => e.id), ["2", "12"]);
  assert.deepEqual(nextUp(library, placesOf({ 11: [1, 5], 12: [0.2, 6] })), []);
  assert.deepEqual(nextUp(library, placesOf({ 2: [1, 5] })), [], "nothing after the last book");
});

test("a series is a collection in order, its unnumbered books last and never said to be next", () => {
  const books = [book(1, "Guide", "A. Rowe", "Tides"), book(2, "The Low Tide", "A. Rowe", "Tides", "1"), book(3, "The High Tide", "B. Lund", "Tides", "2")];
  const [tides] = bookSeries(books);
  assert.deepEqual(tides.entries.map((e) => e.id), ["2", "3", "1"]);
  const all = collectionOf(tides, placesOf({ 2: [1, 5] }));
  assert.deepEqual([all.name, all.read, all.author], ["Tides", 1, "Several authors"]);
  assert.equal(collectionOf({ name: "Tides", entries: books.slice(0, 2) }, new Map()).author, "A. Rowe");
  assert.deepEqual(nextUp(books, placesOf({ 2: [1, 5] })).map((e) => e.id), ["3"]);
  assert.deepEqual(nextUp(books, placesOf({ 2: [1, 5], 3: [1, 6] })), []);
});

test("a book its series is named after is in it, and another author's of that name isn't", () => {
  const books = [book(1, "Mistborn", "Sanderson, B."), book(2, "The Well", "B. Sanderson", "Mistborn", "2"), book(3, "Mistborn", "C. Other"), book(4, "Salt Roads", "A. Rowe")];
  assert.deepEqual(bookSeries(books).map((s) => s.entries.map((e) => e.id)), [["1", "2"]], "it's the first");
  assert.deepEqual(nextUp(books, placesOf({ 1: [1, 5] })).map((e) => e.id), ["2"]);
  const numbered = [...books, book(7, "The Empire", "B. Sanderson", "Mistborn", "1")];
  assert.deepEqual(bookSeries(numbered).map((s) => s.entries.map((e) => e.id)), [["2", "7", "1"]], "unless another is");
  const before = [book(8, "The Eve", "B. Sanderson", "Mistborn", "0.5"), ...books];
  assert.deepEqual(bookSeries(before).map((s) => s.entries.map((e) => e.id)), [["8", "1", "2"]], "after what's before the first");
  assert.deepEqual(nextUp(before, placesOf({ 8: [1, 5] })).map((e) => e.id), ["1"]);
  assert.deepEqual(nextUp(before, placesOf({ 1: [1, 5] })).map((e) => e.id), ["2"]);
  assert.deepEqual(bookSeries([books[0], books[2], books[3]]), [], "books called the same are no series");
  assert.deepEqual(bookSeries([book(5, "Low", "A. Rowe", "Tides", "1"), book(6, "Low", "A. Rowe", "Tides", "1")]), [], "nor two copies of one");
  assert.equal(bookSeries([book(5, "Tales", "A. Rowe", "Tides", "1"), book(6, "Tales", "A. Rowe", "Tides", "2")]).length, 1, "two volumes called the same are");
  assert.deepEqual(bookSeries([book(5, "Low", "A. Rowe", "Tides"), book(6, "Low", "A. Rowe", "Tides", "1")]), [], "a copy without its number is a copy");
});

test("having read a book without a number doesn't hide what comes next", () => {
  const books = [book(1, "Guide", "A. Rowe", "Tides"), book(2, "Low", "A. Rowe", "Tides", "1"), book(3, "High", "A. Rowe", "Tides", "2")];
  assert.deepEqual(nextUp(books, placesOf({ 1: [1, 9], 2: [1, 5] })).map((e) => e.id), ["3"]);
  assert.deepEqual(nextUp(books, placesOf({ 1: [1, 9] })), [], "nor does it say where you are");
  assert.deepEqual(nextUp(books, placesOf({ 1: [0.5, 9], 2: [1, 5] })), [], "one being read is next itself");
});

test("another copy of a book that's read isn't next", () => {
  const books = [book(1, "Low", "A. Rowe", "Tides", "1"), book(2, "Low", "A. Rowe", "Tides", "1"), book(3, "High", "A. Rowe", "Tides", "2")];
  assert.deepEqual(nextUp(books, placesOf({ 1: [1, 5] })).map((e) => e.id), ["3"]);
  const named = [book(4, "Tides", "A. Rowe"), book(5, "Tides", "A. Rowe"), book(3, "High", "A. Rowe", "Tides", "2")];
  assert.deepEqual(nextUp(named, placesOf({ 4: [1, 5] })).map((e) => e.id), ["3"]);
  const loose = [book(6, "Low", "A. Rowe", "Tides"), book(1, "Low", "A. Rowe", "Tides", "1"), book(3, "High", "A. Rowe", "Tides", "2")];
  assert.deepEqual(nextUp(loose, placesOf({ 6: [1, 5] })).map((e) => e.id), ["3"], "the only book called that, number or not");
});

test("a copy without a number of volumes called the same could be any of them", () => {
  const books = [book(1, "Tales", "A. Rowe", "Tides", "1"), book(2, "Tales", "A. Rowe", "Tides", "2"), book(3, "Tales", "A. Rowe", "Tides", "3"), book(4, "Tales", "A. Rowe", "Tides")];
  assert.deepEqual(nextUp(books, placesOf({ 1: [1, 5], 4: [1, 9] })).map((e) => e.id), ["2"], "so it hides none");
  assert.deepEqual(nextUp(books, placesOf({ 4: [1, 9] })), [], "nor says where you are");
});

test("one author spelled several ways is still one author of a collection", () => {
  const by = (...names) => collectionOf({ name: "Tides", entries: names.map((n, i) => book(i, `Tide ${i}`, n, "Tides")) }, new Map()).author;
  assert.equal(by("Rowe, A. B.", "A.B. Rowe", "A. B. Rowe"), "A.B. Rowe");
  assert.equal(by("Rowe, A.", null), "Rowe, A.");
  assert.equal(by("A. Rowe", "B. Rowe"), "Several authors");
  assert.equal(by(null), null);
});

test("suggestions are unread titles by authors you've read, leaving out what's shown already", () => {
  const places = placesOf({ 1: [1, 9] });
  const titles = titlesOf(library, places);
  assert.deepEqual(names(byAuthorsRead(titles)), ["The High Tide", "Salt Roads"]);
  assert.deepEqual(names(byAuthorsRead(titles, new Set(["2"]))), ["Salt Roads"]);
  assert.deepEqual(byAuthorsRead(titlesOf(library, new Map())), []);
  assert.deepEqual(names(alsoBy(titles[4], titles)), ["The Low Tide", "The High Tide"]);
  assert.deepEqual(alsoBy(titles[6], titles), [], "no author, nothing by them");
});
