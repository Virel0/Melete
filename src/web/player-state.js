// Why the picture is black or still, said on it: a card in the middle of the dimmed picture with
// a heading, a sentence and at most one or two buttons. One says at a time; each says which
// kind it is, so the event that ends it clears only its own. It's a live region, so the words
// are read out as they change.
//
// stateCard(s) → { el, show, clear, kind } for the player's state `s` (its video):
// - show(kind, { heading, text, actions, tone }): `heading` words or nodes, `actions` buttons,
//   `tone` "fail" for a failure (its icon in the danger colour).
// - clear(kind): takes the card away if it's still saying `kind` (or whatever it says, given
//   nothing).
// It also watches the video itself: the picture stalling for a while while it plays lowers
// Auto's quality (`lowered`, true when it did), else offers a lower quality (`lowerQuality`,
// when there's one to offer), and the browser refusing to start
// it on its own asks for a press of Play. Playing again clears both.
//
// The party's own states (waiting for someone, paused by someone, starting in 3, the party
// ended) are shown by watch-together.js and guest-party.js through the same card.

import { h, plural } from "/web/lib.js";
import { icon } from "/web/music-controls.js";
import { countdown, startsIn } from "/web/party-clock.js";
import { atEnd } from "/web/party-intent.js";

// How long the picture may stall while playing before the card offers a lower quality.
const SLOW_AFTER_MS = 5000;

export function stateCard(s, { lowered = null, lowerQuality = null, stuck = null } = {}) {
  const mark = h("span", { class: "state-icon", "aria-hidden": "true" });
  const heading = h("h2", { class: "state-heading" });
  const text = h("p", { class: "state-text" });
  const actions = h("div", { class: "state-actions" });
  const el = h("div", { class: "state-card", role: "status", hidden: true }, mark, heading, text, actions);
  let shown = null;
  const show = (kind, { heading: words, text: sentence = "", actions: buttons = [], tone = "wait" }) => {
    shown = kind;
    el.dataset.tone = tone;
    mark.replaceChildren(icon(tone === "fail" ? "close" : tone === "play" ? "play" : "pause"));
    heading.replaceChildren(...[words].flat());
    text.textContent = sentence;
    actions.replaceChildren(...buttons);
    el.hidden = false;
    s.video.closest(".stage")?.classList.add("stated");
  };
  const clear = (kind = null) => {
    if (kind && shown !== kind) return;
    shown = null;
    el.hidden = true;
    s.video.closest(".stage")?.classList.remove("stated");
  };
  // `onStuck`, set later, stands in for `stuck` (a guest's player sets it once it loads).
  const card = { el, show, clear, kind: () => shown, video: s.video, onStuck: null };
  watchVideo(s.video, { show, clear, lowered, lowerQuality, stuck: () => (stuck ?? card.onStuck)?.() });
  return card;
}

// A button for the card: the main one filled, the others secondary.
export function stateButton(label, onclick, main = false) {
  return h("button", { type: "button", class: main ? "" : "quiet", onclick }, label);
}

// A seek that never ends, though what it seeks to may be buffered (the browser's player left
// suspended after the tab was frozen in the background, say): asked again once, then the
// source is loaded again (`stuck()`), rather than leaving the picture loading for good.
const STUCK_SEEK_MS = 6000;
function watchSeeks(video, stuck) {
  let timer = null;
  let again = false;
  video.addEventListener("seeking", () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (!video.seeking) return;
      if (!again) {
        again = true;
        video.currentTime = video.currentTime;
        return;
      }
      again = false;
      stuck();
    }, STUCK_SEEK_MS);
  });
  for (const event of ["seeked", "emptied"]) video.addEventListener(event, () => ((again = false), clearTimeout(timer)));
}

// The stalls and refusals the video itself shows.
function watchVideo(video, { show, clear, lowered, lowerQuality, stuck }) {
  watchSeeks(video, stuck);
  let slow = null;
  video.addEventListener("waiting", () => {
    clearTimeout(slow);
    if (video.paused) return;
    slow = setTimeout(() => {
      if (video.paused || video.readyState >= 3) return;
      // Auto lowers the quality itself, and says so (auto-quality.js).
      if (lowered?.()) return;
      const lower = lowerQuality?.();
      show("slow", {
        heading: "The picture is still loading",
        text: lower ? "The connection is slower than this quality needs. A lower quality starts sooner." : "The connection is slower than the video needs. It plays on once enough has come.",
        actions: lower ? [stateButton(lower.label, lower.choose)] : [],
      });
    }, SLOW_AFTER_MS);
  });
  for (const event of ["playing", "pause", "seeking", "emptied"]) {
    video.addEventListener(event, () => {
      clearTimeout(slow);
      clear("slow");
    });
  }
  // Playing again: what stopped it is over, a failure to load too (tried again after a drop).
  video.addEventListener("playing", () => (clear("blocked"), clear("opening"), clear("failed"), clear("behind")));
}

// Why a video stopped with a media error: the connection, when it was the network that failed
// (a direct stream cut off), else the browser.
export function mediaFailure(video) {
  const MEDIA_ERR_NETWORK = 2;
  if (video.error?.code === MEDIA_ERR_NETWORK) return "The connection to Melete was lost. Check the network, then try again.";
  return "The video can't be played in this browser.";
}

// A watch party that no longer waits for this viewer's stalls (holdBudget, party-intent.js):
// said until the picture moves again; the player catches up by jumping to the party.
export function sayBehind(card) {
  card?.show("behind", { heading: "Your connection is behind", text: "Catching up with the party: it plays on without waiting.", tone: "wait" });
}

// What to say when the browser won't start the video by itself.
export function blocked(card, video) {
  card.show("blocked", {
    heading: "Press Play to start",
    text: "This browser waits for a press before it plays a video with sound.",
    actions: [stateButton("Play", () => video.play().catch(() => {}), true)],
    tone: "play",
  });
}

// "Sam", "Sam and Ana", "Sam, Ana and Jo".
function names(list) {
  return list.length < 2 ? list.join("") : `${list.slice(0, -1).join(", ")} and ${list.at(-1)}`;
}

// The party's waits on the card, from the party as the server last sent it (null when this
// player isn't on the party's file), counted down on the server's clock (`clock`, party-clock.js):
// who it's waiting for and how long before it plays on without them, or that it's waiting for
// this viewer. Called again each second while it waits, so the count moves.
export function sayParty(card, party, clock) {
  const waits = party?.waits ?? [];
  if (!card || !waits.length) return card?.clear("party-wait");
  const left = (w) => Math.max(0, Math.ceil((w.ends_at - clock.now()) / 1000));
  const mine = waits.find((w) => w.you);
  const others = waits.filter((w) => !w.you);
  if (mine && !others.length) {
    return card.show("party-wait", {
      heading: "Everyone's waiting for you",
      text: `Your picture is still loading. The party plays on in ${plural(left(mine), "second", "seconds")}, and you join in as soon as it's ready.`,
    });
  }
  const one = others.length === 1;
  const soonest = Math.min(...others.map(left));
  card.show("party-wait", {
    heading: `Waiting for ${names(others.map((w) => w.name))} to catch up`,
    text: `The party plays on without ${one ? "them" : "them all"} in ${plural(soonest, "second", "seconds")}, and ${one ? "they join" : "each joins"} in when ready.`,
  });
}

// What someone else last did to the party (`last_change`), said on the picture: who paused it,
// until it plays again; who jumped or moved it on to the next episode, for a few seconds. What
// this viewer did isn't said back to them, and a wait says more than any of these.
const SAID_FOR_MS = 4000;
export function sayChange(card, party, clock) {
  const c = party?.last_change;
  if (!card) return;
  if (!c || c.you || party.waits?.length) return card.clear("party-change");
  const fresh = clock.now() - c.at < SAID_FOR_MS;
  // Stopped at the file's end: the video ended, whoever's player said so first.
  if (c.kind === "pause" && !party.playing && atEnd(party.position_ms, card.video?.duration)) {
    return card.show("party-change", { heading: "The end", text: "Anyone in the party can play it again from the start.", tone: "wait" });
  }
  if (c.kind === "pause" && !party.playing) {
    return card.show("party-change", { heading: `Paused by ${c.by}`, text: "Anyone in the party can play it again.", tone: "wait" });
  }
  if (fresh && c.kind === "seek") return card.show("party-change", { heading: `${c.by} jumped to another place`, text: "The party plays on from there.", tone: "play" });
  if (fresh && c.kind === "next") return card.show("party-change", { heading: `${c.by} started the next episode`, text: "The party plays it together.", tone: "play" });
  card.clear("party-change");
}

// A paused or held party playing again counts down to the moment it plays, on everyone's
// picture: "Starting in 3", 2, 1, on the server's clock (`countdown`, party-clock.js), with who
// pressed play unless it was this viewer. A screen reader hears it once, as it starts; the
// figures after are only drawn. Called as the party changes; it keeps its own time between.
const counts = new WeakMap();
const COUNT_SLACK_MS = 20;
export function sayStart(card, party, clock) {
  if (!card) return;
  const was = counts.get(card);
  clearTimeout(was?.timer);
  const going = was && party && was.version === party.version && card.kind() === "party-start";
  const left = party ? countdown(party, clock, going) : 0;
  if (!left) {
    counts.delete(card);
    return card.clear("party-start");
  }
  let figure = h("span", { class: "state-count" }, String(left));
  if (going) {
    // A new node for each new figure, so its arrival is drawn afresh.
    if (was.figure.textContent === figure.textContent) figure = was.figure;
    else was.figure.replaceWith(figure);
  } else {
    const c = party.last_change;
    const who = c && !c.you && c.kind === "play" && clock.now() - c.at < SAID_FOR_MS ? `${c.by} pressed play. ` : "";
    card.show("party-start", {
      heading: [h("span", { class: "visually-hidden" }, `The party plays in ${plural(left, "second", "seconds")}.`), h("span", { "aria-hidden": "true" }, "Starting in ", figure)],
      text: `${who}Everyone starts together.`,
      tone: "play",
    });
  }
  const next = { version: party.version, figure, timer: null };
  counts.set(card, next);
  const ms = startsIn(party, clock);
  next.timer = setTimeout(() => sayStart(card, party, clock), (ms % 1000 || 1000) + COUNT_SLACK_MS);
}

// The party ended while this player was in it: said, and the video plays on here alone.
export function partyEnded(card, words) {
  card?.show("party-ended", { heading: words, text: "This video carries on here, just for you.", actions: [stateButton("Carry on", () => card.clear("party-ended"), true)], tone: "play" });
}
