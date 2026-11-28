// Why the picture is black or still, said on it: a card in the middle of the dimmed picture with
// a heading, a sentence and at most one or two buttons. One says at a time; each says which
// kind it is, so the event that ends it clears only its own. It's a live region, so the words
// are read out as they change.
//
// stateCard(s) → { el, show, clear, kind } for the player's state `s` (its video):
// - show(kind, { heading, text, actions, tone }): `actions` are buttons, `tone` "fail" for a
//   failure (its icon in the danger colour).
// - clear(kind): takes the card away if it's still saying `kind` (or whatever it says, given
//   nothing).
// It also watches the video itself: the picture stalling for a while while it plays offers a
// lower quality (`lowerQuality`, when there's one to offer), and the browser refusing to start
// it on its own asks for a press of Play. Playing again clears both.
//
// The party's own states (waiting for someone, paused by someone, the party ended) are shown
// by watch-together.js through the same card.

import { h } from "/web/lib.js";
import { icon } from "/web/music-controls.js";

// How long the picture may stall while playing before the card offers a lower quality.
const SLOW_AFTER_MS = 5000;

export function stateCard(s, { lowerQuality = null } = {}) {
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
    heading.textContent = words;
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
  watchVideo(s.video, { show, clear, lowerQuality });
  return { el, show, clear, kind: () => shown };
}

// A button for the card: the main one filled, the others secondary.
export function stateButton(label, onclick, main = false) {
  return h("button", { type: "button", class: main ? "" : "quiet", onclick }, label);
}

// The stalls and refusals the video itself shows.
function watchVideo(video, { show, clear, lowerQuality }) {
  let slow = null;
  video.addEventListener("waiting", () => {
    clearTimeout(slow);
    if (video.paused) return;
    slow = setTimeout(() => {
      if (video.paused || video.readyState >= 3) return;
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
  video.addEventListener("playing", () => (clear("blocked"), clear("opening")));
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
// player isn't on the party's file): who it's waiting for, or that it's waiting for this viewer.
// The server doesn't yet say when a wait began or whether it's this viewer's, so the countdown
// is said as "within 30 seconds" and this viewer is found by name; both are to follow its data.
export function sayParty(card, party, me) {
  const waiting = party?.waiting ?? [];
  if (!card || !waiting.length) return card?.clear("party-wait");
  const mine = Boolean(me && waiting.includes(me.username));
  const others = waiting.filter((n) => !me || n !== me.username);
  if (mine && !others.length) {
    return card.show("party-wait", {
      heading: "Everyone's waiting for you",
      text: "Your picture is still loading. The party plays on within 30 seconds, and you join in as soon as it's ready.",
    });
  }
  const one = others.length === 1;
  card.show("party-wait", {
    heading: `Waiting for ${names(others)} to catch up`,
    text: `The party plays on without ${one ? "them" : "them all"} within 30 seconds, and ${one ? "they join" : "each joins"} in when ready.`,
  });
}

// The party ended while this player was in it: said, and the video plays on here alone.
export function partyEnded(card, words) {
  card?.show("party-ended", { heading: words, text: "This video carries on here, just for you.", actions: [stateButton("Carry on", () => card.clear("party-ended"), true)], tone: "play" });
}
