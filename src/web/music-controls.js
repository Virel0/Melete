// The music player's controls, for the bar and for the panel's phone layout: shuffle,
// previous, play or pause, next, repeat, and the scrubber with the time played and the time
// left. transport() makes one set, kept in step with what plays by the audio's and the queue's
// events, so two sets can show at once. Its icons are icons.js's.

import { clock, h } from "/web/lib.js";
import { icon, iconButton } from "/web/icons.js";
import { audio, goNext, goPrevious, seekTo, toggle } from "/web/music-player.js";
import { cycleRepeat, nextIndex, repeating, shuffled, toggleShuffle } from "/web/music-queue.js";

// The icons, drawn by icons.js, as the music pages have always asked this module for them.
export { icon, iconButton };

const REPEAT_WORDS = { off: "Repeat: off", all: "Repeat: all", one: "Repeat: this track" };

export function transport() {
  const shuffle = iconButton("shuffle", "Shuffle", toggleShuffle);
  const prev = iconButton("previous", "Previous track", goPrevious);
  const play = iconButton("play", "Play", toggle, "play");
  const next = iconButton("next", "Next track", goNext);
  const repeat = iconButton("repeat", REPEAT_WORDS.off, cycleRepeat);
  const elapsed = h("span", { class: "time", "aria-hidden": "true" }, "0:00");
  const left = h("span", { class: "time", "aria-hidden": "true" }, "0:00");
  const seek = h("input", { type: "range", min: "0", max: "0", step: "1", value: "0", "aria-label": "Position" });
  const box = h(
    "div",
    { class: "controls" },
    h("div", { class: "buttons" }, shuffle, prev, play, next, repeat),
    h("div", { class: "position" }, elapsed, seek, left),
  );

  // Dragging the slider moves the playhead when it's let go; it follows the music otherwise.
  let dragging = false;
  const times = (at) => {
    const length = Number.isFinite(audio.duration) ? audio.duration : Number(seek.max);
    elapsed.textContent = clock(at);
    left.textContent = `-${clock(Math.max(0, length - at))}`;
    seek.setAttribute("aria-valuetext", `${clock(at)} of ${clock(length)}`);
  };
  seek.addEventListener("pointerdown", () => (dragging = true));
  seek.addEventListener("input", () => times(Number(seek.value)));
  seek.addEventListener("change", () => {
    seekTo(Number(seek.value));
    dragging = false;
  });
  audio.addEventListener("timeupdate", () => {
    if (dragging) return;
    seek.value = String(Math.floor(audio.currentTime));
    times(Math.floor(audio.currentTime));
  });
  audio.addEventListener("durationchange", () => {
    if (Number.isFinite(audio.duration)) seek.max = String(Math.round(audio.duration));
    times(Math.floor(audio.currentTime));
  });
  const playing = (on) => {
    play.replaceChildren(icon(on ? "pause" : "play"));
    play.setAttribute("aria-label", on ? "Pause" : "Play");
    play.title = on ? "Pause" : "Play";
  };
  audio.addEventListener("play", () => playing(true));
  audio.addEventListener("pause", () => playing(false));
  audio.addEventListener("emptied", () => playing(false));
  const queued = () => {
    shuffle.setAttribute("aria-pressed", String(shuffled()));
    const mode = repeating();
    repeat.replaceChildren(icon(mode === "one" ? "repeat-one" : "repeat"));
    repeat.setAttribute("aria-label", REPEAT_WORDS[mode]);
    repeat.title = REPEAT_WORDS[mode];
    repeat.setAttribute("aria-pressed", String(mode !== "off"));
    // Previous always works: it restarts the track when there's nothing before it.
    next.disabled = nextIndex() < 0;
  };
  document.addEventListener("melete:queue", queued);
  document.addEventListener("melete:track", (event) => {
    const track = event.detail.track;
    seek.max = String(Math.round(track?.duration_seconds ?? 0));
    seek.value = "0";
    times(0);
    play.disabled = event.detail.loading;
    queued();
  });
  queued();
  return box;
}
