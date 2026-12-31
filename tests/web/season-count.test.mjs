// A season's count on a series' Manage page (src/web/season-count.js). Run by
// tests/web_logic.rs: `node --test tests/web/season-count.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/season-count.js", import.meta.url), "utf8");
const { groupKind, groupSize, hasOrder, likeliestFirst, seasonCount } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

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

const group = (kind, counts, more = {}) => ({ group_id: "g", name: "G", kind, exact: false, covered: 0, seasons: counts.map((episodes, i) => ({ season: i + 1, episodes })), ...more });

test("an order is told by what it holds", () => {
  assert.equal(groupSize(group(6, [24, 23, 12])), "3 seasons of 24, 23 and 12 episodes");
  assert.equal(groupSize(group(2, [1180])), "one list of 1,180 episodes");
  assert.equal(groupSize(group(5, Array(55).fill(20))), "55 arcs, 1,100 episodes");
  assert.equal(groupSize(group(1, Array(24).fill(50))), "24 seasons, 1,200 episodes");
  assert.equal(groupSize(group(1, [])), "no episodes");
  assert.equal(groupKind(group(5, [1])), "story arcs");
  assert.equal(groupKind(group(null, [1])), null);
});

test("the likeliest order comes first", () => {
  const of = (group_id, kind, covered, exact = false) => group(kind, [1], { group_id, name: group_id, covered, exact });
  const all = [of("arcs", 5, 50), of("streamed", 4, 50), of("few", 1, 10), of("aired", 1, 50), of("exact", 3, 50, true)];
  assert.deepEqual(likeliestFirst(all, null).map((g) => g.group_id), ["exact", "aired", "streamed", "arcs", "few"]);
  assert.deepEqual(likeliestFirst(all, "few").map((g) => g.group_id)[0], "few");
  assert.equal(all[0].group_id, "arcs", "the list given stays as it was");
});
