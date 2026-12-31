// How a book or comic stands in Manage, in words (src/web/manage-book.js). Run by
// tests/web_logic.rs: `node --test tests/web/manage-book.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const file = readFileSync(new URL("../../src/web/manage-book.js", import.meta.url), "utf8");
// The words need none of the page's own modules but how a count is written.
const own = file.replace(/^import .*;$/gm, "");
const plural = "const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`; const number = new Intl.NumberFormat('en');";
const { bookStands, volumeRuns } = await import(`data:text/javascript,${encodeURIComponent(plural + own)}`);

test("a comic says what's here and what isn't", () => {
  assert.deepEqual(bookStands({ state: "missing", volumes: 3, missing: 2 }), { mark: "missing", words: "3 volumes here, 2 missing" });
  assert.deepEqual(bookStands({ state: "missing", volumes: 1, missing: null }), { mark: "missing", words: "1 volume here, looking for more" });
  assert.deepEqual(bookStands({ state: "downloading", volumes: 1, missing: 2 }), { mark: "coming", words: "On its way, 1 volume here" });
  assert.deepEqual(bookStands({ state: "unmonitored", volumes: 2, missing: 4 }), { mark: "off", words: "Not monitored, 2 volumes here" });
  assert.deepEqual(bookStands({ state: "in_library", volumes: 12, missing: 0 }), { mark: "have", words: "12 volumes here" });
});

test("a book is here or it isn't", () => {
  assert.deepEqual(bookStands({ state: "missing", volumes: 0, missing: null }), { mark: "missing", words: "Missing" });
  assert.deepEqual(bookStands({ state: "in_library", volumes: 0, missing: null }), { mark: "have", words: "In the library" });
});

test("missing volumes in a row are one range", () => {
  assert.equal(volumeRuns(["1", "2", "3", "7"]), "1 to 3, 7");
  assert.equal(volumeRuns(["4", "5", "6.5", "8"]), "4, 5, 6.5, 8");
  assert.equal(volumeRuns([]), "");
});
