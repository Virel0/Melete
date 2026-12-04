// A season's count on a series' Manage page (src/web/season-count.js). Run by
// tests/web_logic.rs: `node --test tests/web/season-count.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/season-count.js", import.meta.url), "utf8");
const { hasOrder, seasonCount } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("a season of the order says how much of it is on disk", () => {
  assert.deepEqual(seasonCount({ season: 1, episodes: 500, available: 32 }, true), { words: "32 of 500 episodes", state: "missing" });
  assert.deepEqual(seasonCount({ season: 1, episodes: 12, available: 12 }, true), { words: "12 of 12 episodes", state: "have" });
  assert.deepEqual(seasonCount(undefined, true), { words: "Nothing on disk", state: "missing" });
});

test("a season the order doesn't have is never shown complete", () => {
  assert.deepEqual(seasonCount({ season: 2, episodes: 0, available: 22 }, true), {
    words: "22 episodes on disk, not in this episode order",
    state: "waiting",
  });
  assert.deepEqual(seasonCount({ season: 3, episodes: 0, available: 1 }, true).words, "1 episode on disk, not in this episode order");
});

test("a series with no order yet counts its files as they are", () => {
  assert.deepEqual(seasonCount({ season: 2, episodes: 0, available: 22 }, false), { words: "22 of 22 episodes", state: "have" });
});

test("a series has an order to go by once it's matched and the order's episodes are in", () => {
  const seasons = [{ season: 1, episodes: 500, available: 32 }, { season: 2, episodes: 0, available: 22 }];
  assert.equal(hasOrder({ episode_order: { group_id: "g" }, seasons }), true);
  assert.equal(hasOrder({ episode_order: null, seasons }), false);
  assert.equal(hasOrder({ episode_order: { group_id: null }, seasons: [{ season: 1, episodes: 0, available: 3 }] }), false);
  assert.equal(hasOrder(null), false);
});
