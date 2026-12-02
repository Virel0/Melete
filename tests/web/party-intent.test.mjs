// What a viewer pressed in a watch party, the player's own plays and pauses told from theirs, the
// 1-second repair, waits and tries again (src/web/party-intent.js). Run by tests/web_logic.rs:
// `node --test tests/web/party-intent.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/party-intent.js", import.meta.url), "utf8");
const m = await import(`data:text/javascript,${encodeURIComponent(source)}`);
const { atEnd, followed, mismatch, ours, press, retrier, retryAfter, toSend, waitAfter } = m;

const paused = { playing: false, position_ms: 70_000 };
const playing = { playing: true, position_ms: 70_000 };

test("a play pressed is sent as a play, whatever the player does before it goes", () => {
  // Pressed while the party was paused; by the time it's sent another's play has the player
  // paused for the start a moment ahead. The party already plays: nothing to send.
  const intent = press(null, "play");
  assert.deepEqual(intent, { playing: true, at: null, file: null });
  assert.equal(toSend(intent, playing, 70_300), null);
  // Still paused when it goes: a play from the party's place.
  assert.deepEqual(toSend(intent, paused, 70_000), { position_ms: 70_000, playing: true });
});

test("presses close together go as one: the last play or pause, the last seek", () => {
  let intent = press(null, "pause");
  intent = press(intent, "play");
  assert.equal(toSend(intent, playing, 1), null, "a pause taken back before it went sends nothing");
  intent = press(null, "seek", { at: 170_000 });
  assert.deepEqual(toSend(intent, playing, 150_000), { position_ms: 170_000, playing: true }, "a seek goes where it was made, playing on");
  // Made while the player was held for another's seek's start: still a seek, never a pause.
  assert.deepEqual(toSend(press(null, "seek", { at: 210_000 }), playing, 1), { position_ms: 210_000, playing: true });
  assert.deepEqual(toSend(press(null, "seek", { at: 30_000 }), paused, 1), { position_ms: 30_000, playing: false });
  intent = press(intent, "pause");
  assert.deepEqual(toSend(intent, playing, 1), { position_ms: 170_000, playing: false });
  intent = press(press(null, "pause"), "seek", { at: 30_000 });
  assert.deepEqual(toSend(intent, playing, 1), { position_ms: 30_000, playing: false }, "a seek after a pause stays paused");
  assert.equal(toSend(null, playing, 1), null);
});

test("the player's own plays and pauses are told from the viewer's", () => {
  let list = followed([], false, true, 1000);
  assert.deepEqual(list, [{ kind: "pause", at: 1000 }]);
  assert.equal(followed(list, true, true, 1100).length, 1, "nothing changed, nothing expected");
  // The viewer's play right after isn't the player's pause.
  assert.equal(ours(list, "play", 1200).ours, false);
  const heard = ours(list, "pause", 1200);
  assert.equal(heard.ours, true);
  assert.deepEqual(heard.list, []);
  // Heard once only, and not after it's had its time.
  assert.equal(ours(heard.list, "pause", 1300).ours, false);
  assert.equal(ours(list, "pause", 1000 + m.OURS_MS).ours, false);
  assert.deepEqual(followed(list, false, true, 1000 + m.OURS_MS), [{ kind: "pause", at: 1000 + m.OURS_MS }], "old ones are dropped");
});

test("the 1-second check repairs a player out of step with the party's play or pause", () => {
  const base = { partyPlaying: true, startsInMs: 0, paused: true, ended: false, pending: false, blocked: false, loading: false };
  assert.equal(mismatch(base), "play");
  assert.equal(mismatch({ ...base, partyPlaying: false, paused: false }), "pause");
  assert.equal(mismatch({ ...base, paused: false }), null);
  for (const quiet of [{ pending: true }, { ended: true }, { loading: true }, { blocked: true }, { startsInMs: 1500 }]) {
    assert.equal(mismatch({ ...base, ...quiet }), null, JSON.stringify(quiet));
  }
  // A pause is repaired even where the browser wants a press to play.
  assert.equal(mismatch({ ...base, partyPlaying: false, paused: false, blocked: true }), "pause");
  assert.equal(m.MISMATCH_CHECKS, 2);
});

test("a load into a party under way catches up before the party waits for it", () => {
  assert.equal(waitAfter("stall", 120), m.STALL_WAIT_MS);
  assert.equal(waitAfter("load", 0.4), m.STALL_WAIT_MS, "a new episode's start is waited for");
  assert.equal(waitAfter("load", 120), m.LOAD_WAIT_MS);
  assert.ok(m.LOAD_WAIT_MS > m.STALL_WAIT_MS);
});

test("tries again sooner each time, then at most every 30 s", () => {
  assert.deepEqual([0, 1, 2, 3, 4, 10].map(retryAfter), [2000, 4000, 8000, 16_000, 30_000, 30_000]);
});

test("loading again: after the wait, or at once when the browser is back online", () => {
  const timers = [];
  const listeners = new Map();
  const win = {
    setTimeout: (fn, ms) => timers.push({ fn, ms, live: true }) - 1,
    clearTimeout: (id) => id != null && timers[id] && (timers[id].live = false),
    addEventListener: (type, fn) => listeners.set(type, fn),
    removeEventListener: (type, fn) => listeners.get(type) === fn && listeners.delete(type),
  };
  let loads = 0;
  const r = retrier(() => loads++, win);
  r.soon();
  r.soon();
  assert.deepEqual(timers.map((t) => [t.ms, t.live]), [[2000, false], [4000, true]], "a second ask replaces the first, waiting longer");
  listeners.get("online")();
  assert.equal(loads, 1);
  assert.equal(listeners.size, 0);
  assert.equal(timers[1].live, false, "online went first: the timer's off");
  r.reset();
  r.soon();
  assert.equal(timers.at(-1).ms, 2000);
  timers.at(-1).fn();
  assert.equal(loads, 2);
  r.soon();
  r.stop();
  assert.equal(listeners.size, 0);
  assert.equal(timers.at(-1).live, false);
});

test("a pause at the file's last second is its end", () => {
  assert.equal(atEnd(300_000, 300), true);
  assert.equal(atEnd(299_500, 300), true);
  assert.equal(atEnd(290_000, 300), false);
  assert.equal(atEnd(300_000, NaN), false);
  assert.equal(atEnd(300_000, undefined), false);
});

test("one viewer holds the party at most 3 times in 2 minutes, again after 2 quiet minutes", () => {
  const { holdBudget, HOLDS_MOST, HOLDS_WITHIN_MS, HOLDS_QUIET_MS } = m;
  assert.deepEqual([HOLDS_MOST, HOLDS_WITHIN_MS, HOLDS_QUIET_MS], [3, 120_000, 120_000]);
  const b = holdBudget();
  const s = 1000;
  assert.deepEqual([b.wait(0), b.wait(20 * s), b.wait(40 * s)], [true, true, true]);
  // The fourth within 2 minutes: the party plays on, and goes on doing so while stalls keep coming.
  assert.equal(b.wait(60 * s), false);
  assert.equal(b.behind(), true);
  assert.equal(b.wait(150 * s), false, "stalling still, though the first holds are old");
  // Two minutes without a stall: waited for again.
  assert.equal(b.wait(150 * s + HOLDS_QUIET_MS), true);
  assert.equal(b.behind(), false);
});

test("holds spread out over more than 2 minutes are each waited for", () => {
  const b = m.holdBudget();
  for (let i = 0; i < 8; i++) assert.equal(b.wait(i * 61_000), true, `hold ${i + 1}`);
});

test("a seek while the party is held for someone plays on from there", () => {
  const held = { playing: false, held: true, position_ms: 1000 };
  assert.deepEqual(toSend(press(null, "seek", { at: 50_000 }), held, 1000), { position_ms: 50_000, playing: true });
  // A pause then is a pause; a play waits with it.
  assert.deepEqual(toSend(press(null, "pause"), held, 1000), { position_ms: 1000, playing: false });
  assert.equal(toSend(press(null, "play"), held, 1000), null);
});

test("a pause the page makes itself, hidden or just shown again, isn't the viewer's", () => {
  const { pagesOwn, SHOWN_MS } = m;
  assert.equal(pagesOwn("pause", true, 60_000), true, "a muted video paused in a hidden tab");
  assert.equal(pagesOwn("pause", false, 200), true, "said as the page is shown or resumed");
  assert.equal(pagesOwn("pause", false, SHOWN_MS), false);
  assert.equal(pagesOwn("play", true, 0), false);
  assert.equal(pagesOwn("seek", true, 0), false);
  // No play repaired while hidden; a pause still is.
  const base = { partyPlaying: true, startsInMs: 0, paused: true, ended: false, pending: false, blocked: false, loading: false };
  assert.equal(mismatch({ ...base, hidden: true }), null);
  assert.equal(mismatch({ ...base, partyPlaying: false, paused: false, hidden: true }), "pause");
});

test("a pause in a hidden tab is the browser's only for a muted video outside picture-in-picture", () => {
  const { quietlyHidden } = m;
  assert.equal(quietlyHidden({ hidden: true, muted: true, pip: false }), true);
  // Heard with the tab hidden: paused by a media key, the viewer's.
  assert.equal(quietlyHidden({ hidden: true, muted: false, pip: false }), false);
  // Picture-in-picture: paused by the little window's button, the viewer's.
  assert.equal(quietlyHidden({ hidden: true, muted: true, pip: true }), false);
  assert.equal(quietlyHidden({ hidden: false, muted: true, pip: false }), false);
});

test("a press made on the file before isn't sent once the party has moved on", () => {
  const next = { playing: true, position_ms: 0, file_id: 13 };
  // A seek to the end of episode 1 that reaches the server after the host moved the party to 2.
  assert.equal(toSend(press(null, "seek", { at: 119_900, file: 12 }), next, 0), null);
  assert.equal(toSend(press(null, "pause", { file: 12 }), next, 0), null);
  // On the file the party plays, as before; and a press that names no file is sent.
  assert.deepEqual(toSend(press(null, "seek", { at: 30_000, file: 13 }), next, 0), { position_ms: 30_000, playing: true });
  assert.deepEqual(toSend(press(null, "seek", { at: 30_000 }), next, 0), { position_ms: 30_000, playing: true });
});
