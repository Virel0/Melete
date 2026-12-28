// The web reader's places and keys (src/web/book-places.js). Run by tests/web_logic.rs:
// `node --test tests/web/book-places.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/book-places.js", import.meta.url), "utf8");
const { indexOf, minutesLeft, moodRows, moodsOf, pageKey, pagePlace, panelStep, panelView, readerKind, runs, stripPlace, textPlace } = await import(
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

test("a panel fills the reader, in the middle of it", () => {
  const page = { width: 1000, height: 1500 };
  const shown = { width: 400, height: 600 };
  const stage = { width: 800, height: 600 };
  const panel = { x: 500, y: 0, width: 500, height: 500 };
  const view = panelView(panel, page, shown, stage);
  // 200 pixels tall on the page as it's shown, and 576 once it fills the stage's height.
  assert.equal(view.scale, 2.88);
  // Its middle lands on the middle of the image, which is the stage's.
  assert.ok(Math.abs(view.x + view.scale * 0.4 * 750 - 200) < 1e-9);
  assert.ok(Math.abs(view.y + view.scale * 0.4 * 250 - 300) < 1e-9);
  // The whole page's worth stays about as it was; a tiny one isn't blown up past sharpness.
  assert.equal(panelView({ x: 0, y: 0, ...page }, page, shown, stage).scale, 0.96);
  assert.equal(panelView({ x: 0, y: 0, width: 20, height: 20 }, page, shown, stage).scale, 4);
});

test("panels are stepped through before the page turns", () => {
  assert.equal(panelStep(0, 3, 1), 1);
  assert.equal(panelStep(2, 3, 1), null);
  assert.equal(panelStep(1, 3, -1), 0);
  assert.equal(panelStep(0, 3, -1), null);
  // A page shown whole.
  assert.equal(panelStep(0, 0, 1), null);
  assert.equal(panelStep(0, 0, -1), null);
});

test("the time left is at the reader's own speed", () => {
  const pace = { unit: "words", total: 400, perMinute: 40 };
  const place = { progression: 0.5, totalProgression: 0.625 };
  assert.deepEqual(minutesLeft(pace, book, 1, place), { chapter: 4, all: 4 });
  assert.deepEqual(minutesLeft(pace, book, 0, { progression: 0, totalProgression: 0 }), { chapter: 3, all: 10 });
  // Pages have no words: only the whole comic's.
  const pages = { unit: "pages", total: 4, perMinute: 2 };
  assert.deepEqual(minutesLeft(pages, comic, 0, { progression: 0, totalProgression: 0.25 }), { chapter: null, all: 2 });
  // Not known yet.
  assert.equal(minutesLeft({ ...pace, perMinute: null }, book, 0, place), null);
  assert.equal(minutesLeft(null, book, 0, place), null);
});

test("a webtoon is a strip, and its place is by height", () => {
  const webtoon = {
    metadata: { ...comic.metadata, layout: "scrolled" },
    readingOrder: [
      { href: "p000.jpg", width: 800, height: 2400 },
      { href: "p001.jpg", width: 400, height: 400 },
    ],
    toc: [],
  };
  assert.equal(readerKind(webtoon), "strip");
  assert.equal(readerKind(comic), "pages");
  assert.deepEqual(stripPlace(webtoon, 0, 0.5), {
    href: "p000.jpg", progression: 0.5, totalProgression: 0.375, title: null, text: null,
  });
  assert.equal(stripPlace(webtoon, 1, 1).totalProgression, 1);
  assert.equal(stripPlace(webtoon, 1, 7).totalProgression, 1);
});

test("moods are set for chapters, and scenes inside them are kept", () => {
  const moods = [
    { href: "chapters/c000.json", block: 7, mood: "dark", intensity: 3 },
    { href: "chapters/c001.json", block: 0, mood: "calm", intensity: 1 },
  ];
  const rows = moodRows(book, moods);
  assert.deepEqual(
    rows.map((r) => [r.title, r.mood, r.intensity, r.scenes]),
    [
      ["Front matter", null, 2, 1],
      ["One", "calm", 1, 0],
    ],
  );
  rows[0].mood = "warm";
  rows[1].mood = null;
  assert.deepEqual(moodsOf(rows, moods), [
    { href: "chapters/c000.json", block: 0, mood: "warm", intensity: 2 },
    { href: "chapters/c000.json", block: 7, mood: "dark", intensity: 3 },
  ]);
});

test("a comic's moods are by its chapters, or for all of it", () => {
  const chapters = { ...comic, toc: [{ title: "Chapter 1", start: 0, href: "p000.jpg" }, { title: "Chapter 2", start: 2, href: "p002.jpg" }] };
  const scene = { href: "p003.jpg", block: 0, mood: "tense", intensity: 2 };
  assert.deepEqual(
    moodRows(chapters, [scene]).map((r) => [r.title, r.mood, r.scenes]),
    [
      ["Chapter 1", null, 0],
      ["Chapter 2", null, 1],
    ],
  );
  const whole = moodRows({ ...comic, toc: [] }, [scene]);
  assert.deepEqual(whole.map((r) => [r.title, r.href, r.scenes]), [["All of it", "p000.jpg", 1]]);
  assert.deepEqual(moodsOf(whole, [scene]), [scene]);
});
