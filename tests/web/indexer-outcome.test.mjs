import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../../src/web/indexer-outcome.js", import.meta.url), "utf8");
const { counted, kindOf, why } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const resting = { error: "not asked: the indexer answered 429 (too many requests) a short while ago; it's asked again in 7 minutes" };
const limited = { error: "the indexer answered 429 (too many requests); it isn't asked again for 10 minutes" };
const skipped = { error: "it has no comics or manga categories" };
const failed = { error: "can't reach the indexer: it timed out" };
const words = (n, one, many) => `${n} ${n === 1 ? one : many}`;

test("one left alone for asking too often hasn't failed", () => {
  assert.deepEqual([resting, limited, skipped, failed, { error: null }].map(kindOf), ["resting", "resting", "skipped", "failed", "answered"]);
  assert.equal(why(resting), "it gets too many requests, so it's left alone for 7 minutes");
  assert.equal(why(limited), "it gets too many requests, so it's left alone for 10 minutes");
  assert.equal(why(skipped), "not asked: it has no comics or manga categories");
  assert.equal(why(failed), failed.error);
});

test("the sentence tells the ones left alone from the ones that failed", () => {
  assert.equal(counted([{ error: null }, resting, skipped], 49, words), "3 indexers: 1 answered with 49 results, 1 left alone for now, 1 not asked.");
  assert.equal(counted([{ error: null }, failed], 1, words), "2 indexers: 1 answered with 1 result, 1 failed.");
});
