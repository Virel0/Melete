// The Skip buttons over the picture (the recap's, the intro's, the credits' and the preview's),
// for the household's player (player.js, through player-next.js) and a guest's
// (guest-player.js). Kept apart from Up next, so a guest's page loads none of the household's.

import { announce, api, h } from "/web/lib.js";
import { askedSeek } from "/web/party-clock.js";
import { recapAction, recapWay } from "/web/recap-skip.js";

// What the server's playback preferences say when they can't be read.
export const DEFAULT_PLAYBACK = { autoplay_next: true, countdown_seconds: 10, auto_skip: false };

// The user's playback preferences, asked once for each video: Skip and Up next both follow them.
const asked = new WeakMap();
export function preferences(video) {
  if (!asked.has(video)) asked.set(video, api("/me/playback").catch(() => DEFAULT_PLAYBACK));
  return asked.get(video);
}

// The user's way with recaps, asked once for each video; the default, manual, when it can't be
// read.
const recapsAsked = new WeakMap();
function recapPreference(video) {
  if (!recapsAsked.has(video)) recapsAsked.set(video, api("/me/playback/recaps").catch(() => ({ recaps: "manual" })));
  return recapsAsked.get(video);
}

// A Skip button for the recap, the intro, the credits and the preview, each shown while its
// part plays (over the picture, so in full screen too); null when the episode has none of them.
// The recap's follows the user's way with recaps (`recapButton`). With automatic skipping on,
// the intro and preview are passed over as they start, each once a play: going back into one
// plays it, with its button. An opening or ending new to the
// user (`new`) is never passed over by itself: it plays, with its button, and once it has played
// through the server is told, so it's passed over from then on.
// In a watch party (`together()`, which the caller says) nothing is passed over by itself, as that would move everyone
// unasked: each button says "for everyone", and a press moves the party, the others told who
// jumped. A guest's player is always in one, and has no `fileId`: no preferences are asked (a
// guest's file never has a part `new` to them, so nothing is told the server either).
export function skipButtons(video, segments, fileId, { together }) {
  const skip = h("div", { class: "skip-parts" });
  const skippable = [
    ["Skip intro", segments?.intro, "intro"],
    ["Skip credits", segments?.credits, null],
    ["Skip preview", segments?.preview, "preview"],
  ].filter(([, part]) => part);
  let auto = false;
  if ((skippable.length || segments?.recap) && fileId) preferences(video).then((prefs) => (auto = Boolean(prefs.auto_skip)));
  // Parts already passed over this play by the recap's one jump.
  const passed = new Set();
  if (segments?.recap) skip.append(recapButton(video, segments, fileId, together, passed, () => auto));
  for (const [label, part, passedOver] of skippable) {
    let skipped = !passedOver;
    // New to this user: heard in full the first time, unless they press Skip.
    if (part.new) skipped = true;
    const kind = part === segments.intro ? "intro" : part === segments.credits ? "credits" : null;
    const heard = kind && part.new ? playedThrough(part, () => seenPart(fileId, kind)) : null;
    const button = h("button", { type: "button", hidden: true }, label);
    button.addEventListener("click", () => {
      // Pressed: the viewer's seek, sent to a watch party however soon after it opens.
      askedSeek(video);
      video.currentTime = part.end_seconds;
      button.hidden = true;
      video.focus();
    });
    // Offered from the part's start until a second before its end.
    video.addEventListener("timeupdate", () => {
      const at = video.currentTime;
      heard?.(at);
      // Not before the video has loaded enough to seek: a press then would go nowhere.
      const within = video.readyState >= 1 && at >= part.start_seconds && at < part.end_seconds - 1;
      const party = within && together();
      if (passed.has(part)) skipped = true;
      // In a party nothing is passed over by itself: that would move everyone unasked.
      if (party) skipped = true;
      if (within && auto && !skipped) {
        skipped = true;
        video.currentTime = part.end_seconds;
        announce(`Skipped the ${passedOver}.`);
        return;
      }
      const words = party ? `${label} for everyone` : label;
      if (within && button.textContent !== words) button.textContent = words;
      button.hidden = !within;
    });
    skip.append(button);
  }
  return skip.childElementCount ? skip : null;
}

// The recap's one button, or its one jump, as recap-skip.js decides by the user's way with
// recaps (manual until it's read) and whether their intros are skipped by themselves
// (`autoIntro()`); a guest, who has no way of their own, is offered it by hand, as everything is
// in a party. An intro the jump
// carries past counts as passed over this play (`passed`).
function recapButton(video, segments, fileId, together, passed, autoIntro) {
  let way = "manual";
  if (fileId) recapPreference(video).then((p) => (way = recapWay(p.recaps)));
  let skipped = false;
  let to = null;
  const past = (at) => {
    if (segments.intro && at >= segments.intro.end_seconds) passed.add(segments.intro);
  };
  const button = h("button", { type: "button", hidden: true }, "Skip recap");
  button.addEventListener("click", () => {
    if (to === null) return;
    past(to);
    askedSeek(video);
    video.currentTime = to;
    button.hidden = true;
    video.focus();
  });
  video.addEventListener("timeupdate", () => {
    const party = together();
    // As for the other parts: nothing offered or done before the video can seek.
    const action = video.readyState >= 1 ? recapAction(segments, video.currentTime, { way, autoIntro: autoIntro(), together: party, skipped }) : null;
    // In a party nothing is passed over by itself: that would move everyone unasked.
    if (action && party) skipped = true;
    if (action?.jump !== undefined) {
      skipped = true;
      past(action.jump);
      video.currentTime = action.jump;
      announce(action.said);
    }
    to = action?.offer ? action.to : null;
    const words = action?.offer ? (party ? `${action.offer} for everyone` : action.offer) : null;
    if (words && button.textContent !== words) button.textContent = words;
    button.hidden = !words;
  });
  return button;
}

// Calls `done` once `part` has played through: playing carried the picture past its end (a
// second before it, where its button goes), having played at least half of it. A seek or a Skip
// over it doesn't count. Returns what each time update passes the time to.
function playedThrough(part, done) {
  const end = part.end_seconds - 1;
  let last = null;
  let played = 0;
  let told = false;
  return (at) => {
    const step = last === null ? 0 : at - last;
    // Only small steps forward are playing; a bigger one is a seek or a Skip.
    const playing = step > 0 && step < 2;
    if (playing && last >= part.start_seconds && last < part.end_seconds) played += step;
    const crossed = playing && last < end && at >= end;
    last = at;
    if (!told && crossed && played >= (part.end_seconds - part.start_seconds) / 2) {
      told = true;
      done();
    }
  };
}

// Tells the server the user has seen the file's intro or credits; if that fails, it's only
// left alone once more.
function seenPart(fileId, kind) {
  api(`/files/${fileId}/segments/seen`, { method: "PUT", body: { kind } }).catch(() => {});
}
