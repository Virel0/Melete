import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../../src/web/book-formats.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { ranking } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("formats are taken in order, leaving out empty places", () => {
  assert.deepEqual(ranking(["M4B", "", "MP3", ""]), { formats: ["M4B", "MP3"] });
});

test("a format twice, or none at all, isn't saved", () => {
  assert.deepEqual(ranking(["EPUB", "EPUB"]), { at: 1, error: "EPUB is chosen already." });
  assert.equal(ranking(["", ""]).at, 0);
});
