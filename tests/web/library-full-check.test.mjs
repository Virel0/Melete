// What the fuller check of the libraries says and offers (src/web/library-full-check.js).
// Run by tests/web_logic.rs: `node --test tests/web/library-full-check.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/library-full-check.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");
const { standing, choices } = runInNewContext(`${source}\n({ standing, choices })`, {
  size: (n) => `${n} B`, number: { format: String }, when: (unix) => `day ${unix}`,
  plural: (n, one, many) => `${n} ${n === 1 ? one : many}`,
});
const check = (over) => ({ running: false, waiting: false, files: 10, size: 100, read: 0, read_size: 0, damaged: 0, started_at: 1, finished_at: null, ...over });
const labels = (c) => choices(c).map(([label]) => label);

test("it's started, stopped, carried on, and run again", () => {
  assert.deepEqual([...labels(check({ started_at: null }))], ["Start full check"]);
  assert.deepEqual([...labels(check({ running: true }))], ["Stop"]);
  assert.deepEqual([...labels(check({ read: 4 }))], ["Carry on"]);
  assert.deepEqual([...labels(check({ read: 10, finished_at: 2 }))], ["Read everything again"]);
  assert.deepEqual([...labels(check({ read: 9, finished_at: 2 }))], ["Read 1 file", "Read everything again"]);
  assert.deepEqual([...labels(check({ files: 0, started_at: null }))], []);
  assert.equal(choices(check({ read: 10, finished_at: 2 }))[0][1].everything, true);
});

test("it says how far it is and what it found", () => {
  assert.equal(standing(check({ started_at: null })), "It hasn't been run yet.");
  assert.equal(standing(check({ running: true, waiting: true, read: 4, read_size: 40, damaged: 1 })), "Read 4 of 10 files (40 B of 100 B) so far. 1 damaged. Waiting while someone watches.");
  assert.equal(standing(check({ read: 4, read_size: 40 })), "Stopped after 4 of 10 files (40 B of 100 B). None damaged.");
  assert.equal(standing(check({ read: 9, finished_at: 2 })), "Finished day 2: 9 files read. None damaged. 1 file is new or changed since, or couldn't be read.");
});
