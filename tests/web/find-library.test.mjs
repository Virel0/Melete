import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const web = (name) => readFileSync(new URL(`../../src/web/${name}`, import.meta.url), "utf8").replace(/^import .*$/gm, "").replace(/^export /gm, "");
const stubs = `
class SignedOut extends Error {}
const plural = (n, one, many) => \`\${n} \${n === 1 ? one : many}\`;
const serviceHref = () => "";
const api = async (path) => {
  globalThis.asked.push(path);
  const [, answer] = Object.entries(globalThis.answers).find(([start]) => path.startsWith(start)) ?? [];
  if (answer instanceof Error) throw answer;
  return answer ?? [];
};`;
const shelf = web("book-shelf.js");
const source = `${stubs}\n{ }\n${web("places.js")}\n${shelf.replaceAll("const MOST ", "const SHELF_MOST ").replaceAll("slice(0, MOST)", "slice(0, SHELF_MOST)")}\n${web("find-library.js")}\nexport { librarySearch, booksFor, folded, narrowed, titlesOf };`;
const { booksFor, folded, librarySearch, narrowed, titlesOf } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const none = { items: [], total: 0 };
const book = (id, title, author, series = title, kind = "book") => ({ id: String(id), title, author, series, kind, library_id: 1, path: `api/v1/books/editions/${id}/` });
const rig = (over) => {
  globalThis.asked = [];
  globalThis.answers = { "/movies?": none, "/series?": none, "/people?": [], "/collections": [], "/music/artists?": none, "/music/albums?": none, "/music/tracks?": none, "/playlists": [], "/books/library": [], ...over };
  return librarySearch();
};

test("what's typed is looked for among everything, and empty groups are left out", async () => {
  const find = rig({
    "/movies?": { items: [{ id: 1, title: "Harry Potter and the Goblet of Fire", year: 2005, poster: null }], total: 1 },
    "/music/tracks?": { items: [{ id: 9, title: "Hedwig's Theme", artist: "John Williams", album: "Harry Potter", album_id: 4 }], total: 1 },
    "/books/library": [book(2, "The Goblet of Fire", "J. K. Rowling", "Harry Potter"), book(3, "Dune", "Frank Herbert")],
    "/collections": [{ id: 5, made: false, name: "Harry Potter Collection", poster: null }, { id: 6, made: true, name: "Heists" }],
  });
  const groups = await find("harry potter", 4);
  assert.deepEqual(groups.map((g) => g.key), ["titles", "collections", "songs", "books"]);
  assert.equal(groups[3].items.length, 1, "the book by its series");
  assert.equal(groups[1].items[0].href, "#/collections/5");
  assert.equal(groups[2].items[0].href, "#/music/albums/4?track=9");
  assert.ok(groups[2].items[0].score < groups[0].items[0].score, "found by its album, so under what's called that");
});

test("a series of books is found as a collection, by its name alone", async () => {
  const find = rig({ "/books/library": [book(2, "The Low Tide", "A. Rowe", "Tides"), book(3, "The High Tide", "Rowe, A.", "Tides"), book(4, "Dune", "Frank Herbert")] });
  const groups = await find("tides", 4);
  assert.deepEqual(groups.map((g) => [g.key, g.items.length]), [["collections", 1], ["books", 2]]);
  const { name, href, detail } = groups[0].items[0];
  assert.deepEqual([name, href, detail], ["Tides", "#/books/collection/2", "2 books by A. Rowe"]);
  assert.deepEqual((await find("rowe", 4)).map((g) => g.key), ["books"]);
  assert.deepEqual((await find("dune", 4)).map((g) => g.key), ["books"], "one book is no collection");
});

test("the few things that are read whole are read once", async () => {
  const find = rig({});
  await find("a", 4);
  await find("ab", 4);
  assert.equal(globalThis.asked.filter((p) => p === "/books/library").length, 1);
  assert.equal(globalThis.asked.filter((p) => p.startsWith("/movies?")).length, 2);
});

test("a list that couldn't be read is asked for again, one that's kept from them isn't", async () => {
  const find = rig({ "/books/library": new Error("busy"), "/playlists": Object.assign(new Error("not for you"), { status: 403 }) });
  assert.deepEqual(await find("dune", 4), []);
  globalThis.answers["/books/library"] = [book(4, "Dune", "Frank Herbert")];
  assert.deepEqual((await find("dune", 4)).map((g) => g.key), ["books"]);
  await find("dune", 4);
  const times = (path) => globalThis.asked.filter((p) => p === path).length;
  assert.deepEqual([times("/books/library"), times("/playlists")], [2, 1]);
});

test("the server is asked for what fits closest, and no kind is listed past the limit", async () => {
  const many = (n, make) => Array.from({ length: n }, (_, i) => make(i));
  const find = rig({
    "/books/library": [...many(5, (i) => book(i, `Low Tide ${i}`, "A. Rowe")), book(9, "Tide", "A. Rowe")],
    "/collections": many(4, (i) => ({ id: i, made: true, name: `Tide ${i}` })),
  });
  const [books, collections] = (await find("tide", 3)).sort((a, b) => a.key.localeCompare(b.key));
  assert.deepEqual([books.items.length, books.total, books.more], [3, 6, [["Every book and comic", "#/books?q=tide"]]]);
  assert.equal(books.items[0].name, "Tide");
  assert.deepEqual([collections.items.length, collections.total, collections.more, collections.unsearched], [3, 4, [["Every collection", "#/collections"]], true]);
  for (const list of ["/movies?", "/series?", "/music/artists?", "/music/albums?", "/music/tracks?"]) {
    assert.ok(globalThis.asked.find((p) => p.startsWith(list)).includes("&sort=match"), list);
  }
});

test("the Books page lists every book the search found, however it's spelled", () => {
  const books = ["Amélie's War", "Spider-Man: Blue", "Smoke, and Mirrors", "¿Qué?"].map((title, i) => ({ ...book(i, title, "J. K. Rowe"), authors: ["J. K. Rowe"] }));
  const titles = titlesOf(books, new Map());
  for (const q of ["amelie", "amelies war", "spiderman", "spider man", "smoke and mirrors", "que", "j k rowe", "jk rowe", "SPIDER-MAN: BLUE"]) {
    const found = booksFor(titles, q).map((b) => b.name);
    const listed = narrowed(titles, { q, fold: folded }).map((t) => t.name);
    assert.ok(found.length, q);
    assert.deepEqual(found.filter((name) => !listed.includes(name)), [], q);
  }
  assert.deepEqual(narrowed(titles, { q: "¿", fold: folded }).map((t) => t.name), ["¿Qué?"], "marks alone are looked for as they are");
});

test("a comic is found by what a volume is called, but not by its number", async () => {
  const volume = (id, title) => book(id, title, "K. Mori", "Lantern Row", "manga");
  const find = rig({ "/books/library": [volume(1, "Lantern Row Vol. 1"), volume(2, "Lantern Row v02: The Salt Roads"), volume(3, "Volume 3")] });
  assert.deepEqual((await find("salt roads", 4)).map((g) => [g.key, g.items[0].name]), [["books", "Lantern Row"]]);
  assert.deepEqual(await find("volume", 4), []);
  assert.deepEqual(await find("vol", 4), []);
});

test("someone kept from music still finds the rest", async () => {
  const find = rig({ "/music/": new Error("not for you"), "/people?": [{ id: 7, name: "Ann Example", profile: null, titles: 2 }] });
  const groups = await find("ann", 4);
  assert.deepEqual(groups.map((g) => [g.key, g.items[0].detail]), [["people", "2 titles"]]);
});

test("a list with more than is shown links to all of it", async () => {
  const film = (id) => ({ id, title: `Alien ${id}`, year: null, poster: null });
  const find = rig({ "/movies?": { items: [film(1), film(2)], total: 9 } });
  const [titles] = await find("alien", 2);
  assert.deepEqual(titles.more, [["Every film", "#/movies?q=alien"]]);
});
