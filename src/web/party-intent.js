// What a viewer pressed in a watch party, and when a player waits or tries again: the rules the
// household's player (watch-together.js) and a guest's (guest-party.js) share. No imports:
// tests/web/party-intent.test.mjs loads it as it is.
//
// - press(intent, kind, { at }): a press kept from the moment it's made until it's sent,
//   so what goes is what was pressed, not what the player happens to be doing by then (paused for
//   a start a moment ahead, say). Presses close together go as one: the last play or pause says
//   whether it plays, the last seek where.
// - toSend(intent, party, place): the change to send for it, or null when the party already is as
//   pressed (someone else pressed play first, say).
// - followed(list, wasPaused, isPaused, now) and ours(list, kind, now): the play and pause events
//   the player is about to hear of its own making, while it follows the party, told from the
//   viewer's own; nothing the viewer presses is ignored for being close to a change.
// - mismatch(...): the 1-second check's repair when a player plays while the party is paused, or
//   is paused while it plays.
// - waitAfter(reason, partyAt), retryAfter(tries), atEnd(positionMs, duration), and
//   holdBudget(): how often one viewer's stalls may hold the party.

// How long a play or pause of the player's own making may take to be heard.
export const OURS_MS = 800;

export function press(intent, kind, { at, file = null } = {}) {
  const was = { ...(intent ?? { playing: null, at: null }), file };
  if (kind === "play") return { ...was, playing: true };
  if (kind === "pause") return { ...was, playing: false };
  // A seek keeps the party playing or paused, as it is when it's sent, unless play or pause was
  // pressed too: the player may be paused only for a start a moment ahead.
  return { playing: was.playing, at, file };
}

// `place`: where to send a play or pause that isn't a seek (ms), as the party has it now.
export function toSend(intent, party, place) {
  if (!intent || !party) return null;
  // Pressed on the file before (a seek to its end as the party moved on to the next episode):
  // not the file the party plays now, so it isn't sent. A guest's change names no file.
  if (intent.file != null && intent.file !== party.file_id) return null;
  // A party held for someone is playing, only waiting: a seek then (Skip intro just after the
  // next episode starts, say) plays on from there rather than leaving it paused, a pause pauses
  // it, and a play waits with it.
  const going = party.playing || Boolean(party.held);
  const playing = intent.playing ?? going;
  if (intent.at != null) return { position_ms: intent.at, playing };
  if (playing === going) return null;
  return { position_ms: place, playing };
}

export function followed(list, wasPaused, isPaused, now) {
  const kept = list.filter((e) => now - e.at < OURS_MS);
  return wasPaused === isPaused ? kept : [...kept, { kind: isPaused ? "pause" : "play", at: now }];
}

// Whether a `kind` event is one of the player's own; answers the list without it when it is.
export function ours(list, kind, now) {
  const i = list.findIndex((e) => e.kind === kind && now - e.at < OURS_MS);
  return i < 0 ? { ours: false, list } : { ours: true, list: [...list.slice(0, i), ...list.slice(i + 1)] };
}

// What the player should do to be as the party is: "play", "pause" or null. Nothing while a
// press waits to be sent or answered, while the party's start is still ahead, at the file's end,
// while the player loads, or while the browser waits for a press before it plays (`blocked`);
// no play while the page is hidden, where the browser may pause it again by itself.
export function mismatch({ partyPlaying, startsInMs, paused, ended, pending, blocked, loading, hidden = false }) {
  if (pending || ended || loading) return null;
  if (partyPlaying && startsInMs <= 0 && paused && !blocked && !hidden) return "play";
  if (!partyPlaying && !paused) return "pause";
  return null;
}
// A mismatch seen on this many checks in a row (one a second) is repaired: one alone is the
// moment between a change and the player following it.
export const MISMATCH_CHECKS = 2;

// How long a player that stalls ("stall") or loads ("load") goes before the party waits for it.
// A stall while playing is waited for soon. A load into a party already under way (its place
// `partyAt` seconds past the start: a reload, another quality or audio track) catches up by
// itself when it's ready, as a load at the start (a new episode) can't, so the party waits for
// it only when it takes longer than a quick reload does.
export const STALL_WAIT_MS = 700;
export const LOAD_WAIT_MS = 4000;
export const UNDER_WAY_S = 5;
export function waitAfter(reason, partyAt) {
  return reason === "load" && partyAt >= UNDER_WAY_S ? LOAD_WAIT_MS : STALL_WAIT_MS;
}

// A wait for this player this long is a stall to Auto quality, which lowers the stream: the
// party pauses the player as it waits, so the player's own stall check never sees it playing.
export const LOWER_AFTER_WAIT_MS = 5000;

// How long before trying again to load what failed to load, after `tries` tries.
export function retryAfter(tries) {
  return Math.min(30_000, 2000 * 2 ** Math.max(0, tries));
}

// Whether the party's place is the end of a file `duration` seconds long: a pause there is the
// video ending, not someone pausing it.
export function atEnd(positionMs, duration) {
  return Number.isFinite(duration) && duration > 0 && positionMs / 1000 >= duration - 1;
}

// Calls `again()` after a wait that grows with each try (retryAfter), or as soon as the browser
// is back online, whichever comes first: `soon()` asks for it, `reset()` once it plays, `stop()`
// on leaving. `win` stands in for the browser's window in tests.
export function retrier(again, win = globalThis) {
  let tries = 0;
  let timer = null;
  let go = null;
  const stop = () => {
    win.clearTimeout(timer);
    if (go) win.removeEventListener("online", go);
    go = null;
  };
  return {
    soon() {
      stop();
      go = () => (stop(), again());
      timer = win.setTimeout(go, retryAfter(tries++));
      win.addEventListener("online", go);
    },
    reset: () => (tries = 0),
    tries: () => tries,
    stop,
  };
}

// How often one viewer's stalls may hold the party: the first `most` within `withinMs` are
// waited for; after that the party plays on, and this player catches up by jumping to it, until
// it has gone `quietMs` without stalling. `wait(now)` is asked as a stall is about to hold the
// party, and answers whether it should.
export const HOLDS_MOST = 3;
export const HOLDS_WITHIN_MS = 120_000;
export const HOLDS_QUIET_MS = 120_000;
export function holdBudget({ most = HOLDS_MOST, withinMs = HOLDS_WITHIN_MS, quietMs = HOLDS_QUIET_MS } = {}) {
  let holds = [];
  let behind = false;
  let lastStall = -Infinity;
  return {
    wait(now) {
      if (now - lastStall >= quietMs) behind = false;
      lastStall = now;
      holds = holds.filter((at) => now - at < withinMs);
      if (!behind && holds.length >= most) behind = true;
      if (behind) return false;
      holds.push(now);
      return true;
    },
    behind: () => behind,
  };
}

// The page's own pauses, not the viewer's: a browser pauses a muted video in a hidden tab, and
// a frozen one as it's frozen, and says so as the page comes back. A pause while the page is
// hidden that way (quietlyHidden, below), or within SHOWN_MS of it being shown or resumed,
// isn't sent to the party.
export const SHOWN_MS = 1500;
export function pagesOwn(kind, hidden, sinceShownMs) {
  return kind === "pause" && (hidden || sinceShownMs < SHOWN_MS);
}
let shownAt = -Infinity;
const doc = globalThis.document;
doc?.addEventListener("visibilitychange", () => doc.visibilityState === "visible" && (shownAt = Date.now()));
doc?.addEventListener("resume", () => (shownAt = Date.now()));
// Hidden as the browser treats it: a muted video in a hidden tab, which the browser pauses or
// freezes by itself. A video heard with the tab hidden, or playing in picture-in-picture, is
// paused only by the viewer (a media key, the little window's own button).
export const quietlyHidden = ({ hidden, muted, pip }) => hidden && muted && !pip;
// For the players: whether a `kind` event of `video` now is the page's own.
export const browsersOwn = (kind, video) =>
  pagesOwn(kind, quietlyHidden({ hidden: Boolean(doc?.hidden), muted: Boolean(video?.muted || video?.volume === 0), pip: Boolean(doc?.pictureInPictureElement) }), Date.now() - shownAt);
export const pageHidden = () => Boolean(doc?.hidden);
