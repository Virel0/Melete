// What the player does while a recap plays (src/web/recap-skip.js). Run by tests/web_logic.rs:
// `node --test tests/web/recap-skip.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/recap-skip.js", import.meta.url), "utf8");
const { recapAction, recapWay, runsIntoIntro } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const part = (start, end, more = {}) => ({ start_seconds: start, end_seconds: end, ...more });
// A recap from the start, then a scene of its own, then the intro.
const apart = { recap: part(0, 40), intro: part(70, 160, { new: false }) };
// A recap running straight into the intro, 2 seconds before it.
const joined = { recap: part(0, 38), intro: part(40, 130, { new: false }) };
const newIntro = { recap: part(0, 38), intro: part(40, 130, { new: true }) };

test("off: nothing about a recap is shown or done; manual unless the viewer says otherwise", () => {
  for (const segments of [apart, joined]) {
    for (const at of [0, 10, 37]) {
      assert.equal(recapAction(segments, at, { way: "off", autoIntro: true }), null);
    }
  }
  assert.deepEqual(recapAction(apart, 10), { offer: "Skip recap", to: 40 }, "manual by default");
  assert.equal(recapWay(undefined), "manual");
  assert.equal(recapWay("always"), "manual");
  assert.equal(recapWay("off"), "off");
});

test("manual: Skip recap while it plays, and nothing skipped", () => {
  assert.deepEqual(recapAction(apart, 0, { way: "manual" }), { offer: "Skip recap", to: 40 });
  assert.deepEqual(recapAction(apart, 38.9, { way: "manual", autoIntro: true }), { offer: "Skip recap", to: 40 });
  // Gone a second before its end, and not before it starts or after.
  assert.equal(recapAction(apart, 39, { way: "manual" }), null);
  assert.equal(recapAction(apart, 50, { way: "manual" }), null);
  assert.equal(recapAction({ recap: part(5, 40) }, 4, { way: "manual" }), null);
  assert.equal(recapAction({ intro: part(5, 40) }, 10, { way: "manual" }), null, "no recap");
});

test("automatic: the recap is skipped by itself, once a play", () => {
  assert.deepEqual(recapAction(apart, 1, { way: "automatic" }), { jump: 40, said: "Skipped the recap." });
  // Gone back into it: it plays, with its button.
  assert.deepEqual(recapAction(apart, 1, { way: "automatic", skipped: true }), { offer: "Skip recap", to: 40 });
  // In a watch party nothing is skipped by itself: the button is offered instead.
  assert.deepEqual(recapAction(apart, 1, { way: "automatic", together: true }), { offer: "Skip recap", to: 40 });
});

test("one skip, not two: a recap running into the intro", () => {
  assert.equal(runsIntoIntro(joined.recap, joined.intro), true);
  assert.equal(runsIntoIntro(apart.recap, apart.intro), false);
  assert.equal(runsIntoIntro(part(0, 30), part(36, 100)), false, "more than a few seconds apart");
  assert.equal(runsIntoIntro(part(0, 30), null), false);
  // Manual: one button for both.
  assert.deepEqual(recapAction(joined, 3, { way: "manual" }), { offer: "Skip recap and intro", to: 130 });
  // Automatic, with intros skipped too: one jump from the recap to the intro's end.
  assert.deepEqual(recapAction(joined, 0, { way: "automatic", autoIntro: true }), { jump: 130, said: "Skipped the recap and intro." });
  // Intros not skipped by themselves: the jump stops at the intro, which is offered as ever.
  assert.deepEqual(recapAction(joined, 0, { way: "automatic", autoIntro: false }), { jump: 40, said: "Skipped the recap." });
  // Gone back into it, or in a party: the one button.
  assert.deepEqual(recapAction(joined, 0, { way: "automatic", autoIntro: true, skipped: true }), { offer: "Skip recap and intro", to: 130 });
  assert.deepEqual(recapAction(joined, 0, { way: "automatic", autoIntro: true, together: true }), { offer: "Skip recap and intro", to: 130 });
});

test("an intro new to the viewer is left alone the first time: the jump stops at its start", () => {
  assert.deepEqual(recapAction(newIntro, 0, { way: "automatic", autoIntro: true }), { jump: 40, said: "Skipped the recap." });
  // Pressing the one button is the viewer's own choice.
  assert.deepEqual(recapAction(newIntro, 0, { way: "manual", autoIntro: true }), { offer: "Skip recap and intro", to: 130 });
});
