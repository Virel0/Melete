// Use the preview's real range and refill logic with a monotonic clock.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/preview-readiness.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

function repeated(speed = 1) {
  let now = 0, edge = 8;
  const video = {
    currentTime: 8,
    buffered: { length: 2, start: i => i ? 30 : 0, end: i => i ? 90 : edge },
  };
  const { refillPlan, secondsAhead } = runInNewContext(source + "\n({ refillPlan, secondsAhead })", {
    performance: { now: () => now },
  });
  const plan = refillPlan();
  plan.observe(4, 2, 1, speed);
  assert.equal(plan.target(0).growth, null);
  edge = 8 + 0.5 * speed;
  const ahead = () => secondsAhead(video);
  plan.observe(8, ahead(), 2, speed);
  const { growth } = plan.target(ahead());
  return (ms, seconds) => {
    now = ms;
    edge = video.currentTime + seconds * speed;
    return growth.recovered(ahead(), speed);
  };
}

test("a late burst cannot hide slow delivery over the refill at the chosen speed", () => {
  for (const speed of [0.5, 1, 2]) {
    const progress = repeated(speed);
    assert.equal(progress(4000, 1), false);
    assert.equal(progress(4500, 2), false);
    assert.equal(progress(5000, 3), false);
  }
});

test("the original reserve and later islands do not count as new delivery", () => {
  const progress = repeated();
  assert.equal(progress(1800, 1.5), false);
  assert.equal(progress(2500, 2.5), false);
  assert.equal(progress(2800, 3), false);
  assert.equal(progress(3100, 3.25), false);
  assert.equal(progress(3600, 3.5), true);
});

test("a sustained recovery can still resume early", () => {
  const progress = repeated();
  assert.equal(progress(1000, 1), false);
  assert.equal(progress(1500, 2), false);
  assert.equal(progress(2000, 3), true);
});

test("a pause in delivery discards the previous burst's goal", () => {
  const progress = repeated();
  assert.equal(progress(3000, 1), false);
  assert.equal(progress(3500, 2), false);
  assert.equal(progress(4000, 3), false);
  assert.equal(progress(6000, 4.5), false);
});

test("two slow windows can protect twenty seconds of play at the current speed", () => {
  const { refillPlan } = runInNewContext(source + "\n({ refillPlan })", { performance: { now: () => 0 } });
  for (const speed of [0.5, 1, 2]) {
    for (const [pace, seconds] of [[0.25, 9], [0.625, 8], [0.75, 5]]) {
      const plan = refillPlan();
      for (const t of [0, 2, 4]) plan.observe(t * speed, (4 - t) * (1 - pace) * speed, t * speed, speed);
      const target = plan.target(0);
      assert.equal(target.seconds, seconds);
      assert.ok(target.growth);
    }
  }
});

test("a gap, isolated slowdown or different player cannot extend the first refill", () => {
  const { refillPlan } = runInNewContext(source + "\n({ refillPlan })", { performance: { now: () => 0 } });
  for (const pace of [0, 0.95, 1.5]) {
    const plan = refillPlan();
    plan.observe(0, 3, 0, 1);
    plan.observe(2, 1 + pace * 2, 2, 1);
    plan.observe(4, pace * 2, 4, 1);
    assert.equal(plan.target(0).growth, null);
  }
  const slow = refillPlan(), other = refillPlan();
  for (const t of [0, 2, 4]) slow.observe(t, (4 - t) * 0.5, t, 1);
  other.observe(0, 2, 0, 1);
  assert.equal(other.target(0).seconds, 3);
  slow.clear();
  slow.observe(8, 2, 0, 1);
  slow.observe(10, 1, 2, 1);
  assert.equal(slow.target(0).growth, null);
});

test("a first extended refill can end after two seconds above playback speed", () => {
  for (const speed of [0.5, 1, 2]) {
    let now = 0;
    const plan = runInNewContext(source + "\nrefillPlan()", { performance: { now: () => now } });
    for (const t of [0, 2, 4]) plan.observe(t * speed, (4 - t) * 0.375 * speed, t * speed, speed);
    const { seconds, growth } = plan.target(0);
    assert.equal(seconds, 8);
    const advance = (ms, reserve) => {
      now = ms;
      return growth.recovered(reserve * speed, speed);
    };
    assert.equal(advance(3000, 1.5), false);
    assert.equal(advance(4000, 2.6), false);
    // A dip breaks the streak, even after reaching the ordinary goal.
    assert.equal(advance(5000, 3), false);
    assert.equal(advance(6000, 4.1), false);
    assert.equal(advance(7000, 5.2), true);
  }
});
