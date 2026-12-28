// A comic's volumes as typed when asking for some, and said back (src/web/book-volumes.js).
// Run by tests/web_logic.rs: `node --test tests/web/book-volumes.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/book-volumes.js", import.meta.url), "utf8");
const { comicNumber, volumesAsked, volumesSaid } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("nothing typed asks for all of it, and a plus from a volume on", () => {
  assert.deepEqual(volumesAsked("  "), {});
  assert.deepEqual(volumesAsked("5+"), { from_volume: "5" });
  assert.deepEqual(volumesAsked("10.5 +"), { from_volume: "10.5" });
});

test("ranges and single volumes are listed once each, in the order typed", () => {
  assert.deepEqual(volumesAsked("1-3, 5, 7.5"), { volumes: ["1", "2", "3", "5", "7.5"] });
  assert.deepEqual(volumesAsked("2 2,3"), { volumes: ["2", "3"] });
});

test("what isn't a volume says why", () => {
  assert.match(volumesAsked("one").error, /isn't a volume number/);
  assert.match(volumesAsked("5-3").error, /smaller volume first/);
  assert.match(volumesAsked("x+").error, /isn't a volume number/);
  assert.match(volumesAsked("1-900").error, /at most 500/);
});

test("a request's volumes are said back in words", () => {
  assert.equal(volumesSaid({ volumes: null, from_volume: null }), "All volumes");
  assert.equal(volumesSaid({ volumes: [], from_volume: "5" }), "From volume 5 on");
  assert.equal(volumesSaid({ volumes: ["3"] }), "Volume 3");
  assert.equal(volumesSaid({ volumes: ["1", "2", "5"] }), "Volumes 1, 2 and 5");
});

test("a single chapter isn't shown as the volume of its number", () => {
  assert.equal(comicNumber("c12.5"), "Chapter 12.5");
  assert.equal(comicNumber("12"), "#12");
  assert.equal(comicNumber(null), null);
});
