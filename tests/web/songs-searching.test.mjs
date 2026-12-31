import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const plural = "const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;";
const source = readFileSync(new URL("../../src/web/songs-searching.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { hourly } = await import(`data:text/javascript,${encodeURIComponent(plural + source)}`);

const status = (over) => ({ set_up: true, first: 0, again: 0, next_at: 100, first_per_run: 60, again_per_run: 30, trouble: null, ...over });
const when = (at) => `at ${at}`;

test("a long list says when it will have been gone through", () => {
  const [first, next] = hourly(status({ first: 629 }), when);
  assert.match(first, /^629 songs haven't been searched for yet\./);
  assert.match(first, /about 11 hours\.$/);
  assert.equal(next, "Next searches: at 100.");
});

test("a few are all in the next searches, and the ones not found are told apart", () => {
  const lines = hourly(status({ first: 1, again: 12, next_at: null }), when);
  assert.match(lines[0], /^1 song hasn't been searched for yet\..*all in the next searches\.$/);
  assert.match(lines[1], /nothing right for 12 songs/);
  assert.equal(lines[2], "It's searching now, or about to.");
});

test("without slskd, and with nothing left, it says so", () => {
  assert.match(hourly(status({ set_up: false, first: 5 }), when)[0], /slskd isn't set up/);
  assert.deepEqual(hourly(status({}), when), ["Every wanted song is here or on its way."]);
});
