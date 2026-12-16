// The web reader's places and keys (src/web/book-places.js). Run by tests/web_logic.rs:
// `node --test tests/web/book-places.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/book-places.js", import.meta.url), "utf8");
const { indexOf, pageKey, pagePlace, readerKind, runs, textPlace } = await import(
  `data:text/javascript,${encodeURIComponent(source)}`
);

const comic = {
  metadata: { conformsTo: "https://readium.org/webpub-manifest/profiles/divina" },
  readingOrder: [{ href: "p000.jpg" }, { href: "p001.jpg" }, { href: "p002.jpg" }, { href: "p003.jpg" }],
  toc: [
    { title: "Chapter 1", start: 0 },
    { title: "Chapter 2", start: 2 },
  ],
};

const book = {
  metadata: { conformsTo: "https://readium.org/webpub-manifest/profiles/epub" },
  readingOrder: [{ href: "chapters/c000.json" }, { href: "chapters/c001.json" }],
  toc: [
    { href: "chapters/c000.json", title: "Front matter", words: 100 },
    { href: "chapters/c001.json", title: "One", words: 300 },
  ],
};

test("a manifest says which reader opens it", () => {
  assert.equal(readerKind(comic), "pages");
  assert.equal(readerKind(book), "text");
  assert.equal(readerKind({ metadata: { conformsTo: "https://readium.org/webpub-manifest/profiles/audiobook" } }), "audio");
  assert.equal(readerKind({}), null);
});

test("a place opens at the page or chapter it names, else at the start", () => {
  assert.equal(indexOf(comic, "p002.jpg"), 2);
  assert.equal(indexOf(comic, "p999.jpg"), 0);
  assert.equal(indexOf(book, "chapters/c001.json"), 1);
});

test("a page's place is its share of the comic, the last page the end, in its chapter", () => {
  assert.deepEqual(pagePlace(comic, 0), {
    href: "p000.jpg",
    progression: 0,
    totalProgression: 0.25,
    title: "Chapter 1",
    text: null,
  });
  assert.equal(pagePlace(comic, 3).totalProgression, 1);
  assert.equal(pagePlace(comic, 2).title, "Chapter 2");
});

test("a book's place counts the words before it", () => {
  const place = textPlace(book, 1, 0.5, "x".repeat(300));
  assert.equal(place.href, "chapters/c001.json");
  assert.equal(place.progression, 0.5);
  assert.equal(place.totalProgression, (100 + 150) / 400);
  assert.equal(place.title, "One");
  assert.equal(place.text.length, 200);
  assert.equal(textPlace(book, 0, 7).progression, 1);
  assert.equal(textPlace(book, 0, Number.NaN).progression, 0);
});

test("a quote is cut by characters, never in half of one", () => {
  const text = "a" + "😀".repeat(300);
  const quote = textPlace(book, 0, 0, text).text;
  assert.equal(quote, "a" + "😀".repeat(199));
  assert.equal(Array.from(quote).length, 200);
  assert.doesNotMatch(quote, /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/);
});

test("the arrows follow the page: in a right-to-left comic the left arrow goes on", () => {
  assert.equal(pageKey("ArrowRight", "ltr"), "next");
  assert.equal(pageKey("ArrowLeft", "ltr"), "previous");
  assert.equal(pageKey("ArrowLeft", "rtl"), "next");
  assert.equal(pageKey("ArrowRight", "rtl"), "previous");
  assert.equal(pageKey(" ", "rtl"), "next");
  assert.equal(pageKey("End", "ltr"), "last");
  assert.equal(pageKey("a", "ltr"), null);
});

test("italics are marked runs, never markup", () => {
  assert.deepEqual(runs("plain \u0001slanted\u0002 again <b>"), [
    { text: "plain ", italic: false },
    { text: "slanted", italic: true },
    { text: " again <b>", italic: false },
  ]);
  assert.deepEqual(runs(null), []);
});
