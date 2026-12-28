import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../../src/web/book-adding.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { asComic, taking, unfit } = await import(
  `data:text/javascript,${encodeURIComponent(`const size = (bytes) => \`\${bytes} B\`;${source}`)}`
);

const options = { formats: ["epub", "pdf", "cbz"], max_bytes: 2 ** 31 };
const books = { id: 1, kind: "books" };
const comics = { id: 2, kind: "comics" };

test("a file that can't be taken is said so before it's sent", () => {
  assert.equal(unfit({ name: "Dune.EPUB", size: 10 }, options), null);
  assert.match(unfit({ name: "Dune.mobi", size: 10 }, options), /Only EPUB, PDF and CBZ/);
  assert.match(unfit({ name: "epub", size: 10 }, options), /Only EPUB/);
  assert.match(unfit({ name: "Dune.pdf", size: 2 ** 31 + 1 }, options), /at most/);
});

test("a file goes only where its kind does, and a PDF is a comic in a comics library", () => {
  assert.deepEqual(taking("book", [books, comics]), [books]);
  assert.deepEqual(taking("comic", [books, comics]), [comics]);
  assert.deepEqual(taking("either", [books, comics]), [books, comics]);
  assert.equal(asComic("either", comics), true);
  assert.equal(asComic("either", books), false);
  assert.equal(asComic("comic", undefined), true);
});
