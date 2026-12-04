// What the player does about a recap while it plays, by the viewer's own way with recaps (GET
// /me/playback/recaps): "off", nothing is shown or done; "manual" (the default), a Skip recap
// button; and
// "automatic", the recap is skipped by itself as it starts, once a play (going back into it
// plays it, with its button). One skip, not two: a recap that runs straight into the intro
// (ending within a few seconds of its start) is offered as one "Skip recap and intro", and
// skipped by itself, when intros are too (the viewer's `auto_skip`), from its start to the
// intro's end in one go. An intro new to the viewer (`new`) is still left alone the first
// time, so that jump stops at the intro's start. In a watch party nothing is skipped by
// itself: the button is offered instead. No imports, so Node's tests load it as it is.

// A recap ending this close before the intro's start runs straight into it.
export const JOINED_SECONDS = 5;

const WAYS = ["off", "manual", "automatic"];

// The way the server gave, or the default, "manual", for anything else.
export function recapWay(value) {
  return WAYS.includes(value) ? value : "manual";
}

// Whether `recap` runs straight into `intro` (both as GET /files/{id}/segments gives them).
export function runsIntoIntro(recap, intro) {
  if (!recap || !intro) return false;
  const gap = intro.start_seconds - recap.end_seconds;
  return gap >= -1 && gap <= JOINED_SECONDS;
}

// What to do at `at` seconds: null for nothing; { offer, to } for a button saying `offer` that
// goes to `to`; or { jump, said } to go to `jump` by itself and say `said`. `way` is the
// viewer's way with recaps, `autoIntro` whether their intros are skipped by themselves,
// `together` whether the player is in a watch party, `skipped` whether this recap was already
// skipped by itself this play. A recap is offered from its start until a second before its end.
export function recapAction(segments, at, { way = "manual", autoIntro = false, together = false, skipped = false } = {}) {
  const recap = segments?.recap;
  if (!recap || recapWay(way) === "off") return null;
  if (!(at >= recap.start_seconds && at < recap.end_seconds - 1)) return null;
  const intro = segments.intro;
  const joined = runsIntoIntro(recap, intro);
  if (way === "automatic" && !together && !skipped) {
    if (joined && autoIntro && !intro.new) return { jump: intro.end_seconds, said: "Skipped the recap and intro." };
    // Stops at the intro: it's offered, or played the first time, as its own rule says.
    return { jump: joined ? intro.start_seconds : recap.end_seconds, said: "Skipped the recap." };
  }
  if (joined) return { offer: "Skip recap and intro", to: intro.end_seconds };
  return { offer: "Skip recap", to: recap.end_seconds };
}
