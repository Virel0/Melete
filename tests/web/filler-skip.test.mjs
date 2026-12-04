// Filler tags, the next episode for someone who skips filler, and the filler data's credit
// (src/web/filler-skip.js). Run by tests/web_logic.rs: `node --test tests/web/filler-skip.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/filler-skip.js", import.meta.url), "utf8");
const { creditParts, fillerTag, nearEpisode, nextBySkipping } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const file = (id) => [{ id }];
// Episodes 1 to 8 as a season lists them: 2-3 filler, 4 mixed, 5 anime-canon, 6 unknown (no
// mark), 7 filler without a file, 8 canon.
const season = [
  { episode: 1, filler: "canon", files: file(1) },
  { episode: 2, filler: "filler", files: file(2) },
  { episode: 3, filler: "filler", files: file(3) },
  { episode: 4, filler: "mixed", files: file(4) },
  { episode: 5, filler: "anime-canon", files: file(5) },
  { episode: 6, filler: null, files: file(6) },
  { episode: 7, filler: "filler", files: [] },
  { episode: 8, filler: "canon", files: file(8) },
];
const next = (past, skipping) => nearEpisode(season, past, true, skipping)?.episode ?? null;

test("without skipping, the next episode is the next one with a file, filler or not", () => {
  assert.equal(next(1, false), 2);
  assert.equal(next(2, false), 3);
  assert.equal(next(6, false), 8, "one without a file is passed over");
  assert.equal(next(8, false), null);
  assert.equal(next(null, false), 1);
});

test("skipping passes over only episodes marked filler", () => {
  assert.equal(next(1, true), 4, "the filler run, then a mixed episode, which is story");
  assert.equal(next(4, true), 5, "anime-canon is story");
  assert.equal(next(5, true), 6, "an episode without a mark is story");
  // A filler episode chosen by hand plays; what comes after it skips the rest of the run.
  assert.equal(next(2, true), 4);
  assert.equal(nearEpisode(season.slice(1, 3), null, true, true), null, "a season of nothing but filler has none");
});

test("going back never skips", () => {
  assert.equal(nearEpisode(season, 4, false, true).episode, 3);
  assert.equal(nearEpisode(season, null, false, true).episode, 8);
});

test("filler and mixed episodes are tagged, whether or not filler is skipped", () => {
  assert.equal(fillerTag({ filler: "filler" }), "Filler");
  assert.equal(fillerTag({ filler: "mixed" }), "Mixed");
  for (const filler of ["canon", "anime-canon", null, undefined]) assert.equal(fillerTag({ filler }), null);
});

test("the credit links the data's page and its licence where it names them", () => {
  const source = {
    name: "FillerLists",
    url: "https://example.com/data",
    credit: "Anime filler data from FillerLists (https://example.com/data) and its sources, under CC BY-SA 4.0.",
    licence: { name: "CC BY-SA 4.0", url: "https://creativecommons.org/licenses/by-sa/4.0/" },
  };
  assert.deepEqual(creditParts(source), [
    "Anime filler data from ",
    { text: "FillerLists", href: "https://example.com/data" },
    " and its sources, under ",
    { text: "CC BY-SA 4.0", href: "https://creativecommons.org/licenses/by-sa/4.0/" },
    ".",
  ]);
  // Only web pages are linked; words not in the credit link nothing.
  assert.deepEqual(creditParts({ ...source, url: "javascript:alert(1)", credit: "Data from FillerLists.", licence: { name: "CC0", url: "https://x.test/" } }), ["Data from FillerLists."]);
});

test("the next episode is asked afresh whether filler is skipped, each answer found once", async () => {
  const asked = [];
  const next = nextBySkipping((skipping) => {
    asked.push(skipping);
    return nearEpisode(season, 1, true, skipping)?.episode ?? null;
  });
  // A watch party's switch learnt after the player opened: the answer follows it.
  assert.equal(await next(false), 2);
  assert.equal(await next(true), 4);
  assert.equal(await next(true), 4);
  assert.equal(await next(undefined), 2);
  assert.deepEqual(asked, [false, true]);
});

test("a failed look for the next episode is tried again", async () => {
  let fail = true;
  const next = nextBySkipping(() => {
    if (fail) throw new Error("offline");
    return 8;
  });
  await assert.rejects(next(true));
  fail = false;
  assert.equal(await next(true), 8);
});
