// The player's own controls over the picture, in full screen too: the seek bar the width of the
// picture, then Pause (or Play), back and forward ten seconds, the sound and the time on the
// left; the next episode, the panels (Subtitles and audio, Settings, Watch together), picture in
// picture and full screen on the right. They fade out after a few seconds of nothing
// while the video plays, and come back on any movement, touch or key; they stay while paused,
// while a panel is open or while focus is on them. A click on the picture plays or pauses; on a
// touch screen the first tap only brings them back. Waiting for the video shows a spinner, and
// each jump back or forward shows how far it went (player-jump.js).

import { clock, h } from "/web/lib.js";
import { icon } from "/web/music-controls.js";
import { jump, jumpFlash } from "/web/player-jump.js";

// Seconds the back and forward buttons move.
const STEP = 10;
// How long the controls stay with nothing happening, while the video plays.
const HIDE_AFTER_MS = 3000;

// The controls for `video` on `stage`. `seek` is the seek bar, `panels` what panelButtons gave,
// `fullscreen()` goes in or out. Returns { el, stop, wake, offerNext }: the overlay for the
// stage, what takes its page-wide listeners away on leaving, what brings the controls back, and
// what shows Next episode once it's known, given a promise of what plays it (null for none).
// The sound this browser keeps from one video to the next, its volume and whether it's muted, so
// the next episode plays as loud as the last. Each device keeps its own, and nothing is sent
// anywhere, so in a watch party everyone's sound stays their own.
const SOUND_KEY = "melete.sound";

function keepSound(video) {
  try {
    const kept = JSON.parse(localStorage.getItem(SOUND_KEY) ?? "null");
    if (Number.isFinite(kept?.volume) && kept.volume >= 0 && kept.volume <= 1) video.volume = kept.volume;
    if (typeof kept?.muted === "boolean") video.muted = kept.muted;
  } catch {
    // Storage off or unreadable: the browser's own volume.
  }
  video.addEventListener("volumechange", () => {
    try {
      localStorage.setItem(SOUND_KEY, JSON.stringify({ volume: video.volume, muted: video.muted }));
    } catch {
      // Storage off: the sound holds for this video only.
    }
  });
}

export function controlBar(video, stage, { seek, panels, fullscreen }) {
  keepSound(video);
  const control = (name, label, onclick, extra = "") =>
    h("button", { type: "button", class: `icon control ${extra}`.trim(), "aria-label": label, title: label, onclick }, icon(name));
  const play = control("play", "Play", () => toggle(video), "control-play");
  const nextEpisode = control("next", "Next episode", null, "control-next");
  nextEpisode.hidden = true;
  nextEpisode.dataset.short = "Next";
  const offerNext = (next) =>
    next.then((go) => {
      if (!go) return;
      nextEpisode.addEventListener("click", go);
      nextEpisode.hidden = false;
    });
  // Not on a phone's narrow screen, where the row has room for the rest only.
  const back = control("back", `Back ${STEP} seconds`, () => jump(video, -STEP), "control-wide");
  const ahead = control("forward", `Forward ${STEP} seconds`, () => jump(video, STEP), "control-wide");
  const mute = control("volume", "Mute", () => (video.muted = !video.muted));
  const volume = h("input", { type: "range", class: "volume", min: "0", max: "1", step: "0.05", value: String(video.volume), "aria-label": "Volume" });
  volume.addEventListener("input", () => {
    video.volume = Number(volume.value);
    video.muted = video.volume === 0;
  });
  const time = h("span", { class: "control-time" });
  const total = h("span", { class: "control-total" });
  const pip = document.pictureInPictureEnabled ? control("pip", "Picture in picture", () => pictureInPicture(video), "control-wide") : null;
  const screen = control("fullscreen", "Full screen", () => fullscreen()?.catch?.(() => {}));
  const big = h("button", { type: "button", class: "stage-play", "aria-label": "Play", onclick: () => toggle(video) }, icon("play"));
  const spinner = h("div", { class: "stage-waiting", role: "status", "aria-label": "Loading" });
  const flash = jumpFlash(video);
  const el = h(
    "div",
    { class: "player-chrome" },
    big,
    spinner,
    flash.el,
    panels.host,
    h(
      "div",
      { class: "control-bar" },
      seek,
      h(
        "div",
        { class: "control-row" },
        play,
        back,
        ahead,
        mute,
        volume,
        h("span", { class: "control-clock" }, time, total),
        h("span", { class: "control-gap" }),
        // On a phone these sit under the picture, with their names (watch.css).
        h("span", { class: "control-more" }, nextEpisode, ...panels.buttons),
        pip,
        screen,
      ),
    ),
  );

  const drawPlay = () => {
    const playing = !video.paused;
    play.replaceChildren(icon(playing ? "pause" : "play"));
    play.setAttribute("aria-label", playing ? "Pause" : "Play");
    play.title = playing ? "Pause" : "Play";
    big.hidden = playing;
    stage.classList.toggle("paused", !playing);
  };
  const drawSound = () => {
    const silent = video.muted || video.volume === 0;
    mute.replaceChildren(icon(silent ? "muted" : "volume"));
    mute.setAttribute("aria-label", silent ? "Unmute" : "Mute");
    mute.title = silent ? "Unmute" : "Mute";
    volume.value = String(video.muted ? 0 : video.volume);
  };
  const drawTime = () => {
    const end = Number.isFinite(video.duration) ? video.duration : null;
    time.textContent = clock(video.currentTime);
    total.textContent = end ? ` / ${clock(end)}` : "";
  };
  const drawScreen = () => {
    const full = document.fullscreenElement === stage;
    screen.replaceChildren(icon(full ? "exit-fullscreen" : "fullscreen"));
    screen.setAttribute("aria-label", full ? "Exit full screen" : "Full screen");
    screen.title = full ? "Exit full screen" : "Full screen";
  };
  for (const event of ["play", "pause", "ended", "emptied"]) video.addEventListener(event, () => (drawPlay(), wake()));
  video.addEventListener("volumechange", drawSound);
  for (const event of ["timeupdate", "durationchange", "loadedmetadata"]) video.addEventListener(event, drawTime);
  video.addEventListener("waiting", () => stage.classList.add("waiting"));
  for (const event of ["playing", "canplay", "pause", "error"]) video.addEventListener(event, () => stage.classList.remove("waiting"));
  document.addEventListener("fullscreenchange", drawScreen);

  // Out of the way while it plays and nothing happens; back on anything.
  let timer = null;
  const hide = () => {
    // Keyboard focus on a control keeps them; a mouse click leaves focus there but shouldn't.
    const busy = video.paused || panels.isOpen() || Boolean(el.querySelector(":focus-visible"));
    stage.classList.toggle("idle", !busy);
  };
  const wake = () => {
    stage.classList.remove("idle");
    clearTimeout(timer);
    timer = setTimeout(hide, HIDE_AFTER_MS);
  };
  stage.addEventListener("pointermove", wake);
  stage.addEventListener("keydown", wake);
  el.addEventListener("focusin", wake);
  document.addEventListener("keydown", wake);
  // A click on the picture plays or pauses; a tap on a touch screen first brings the controls.
  video.addEventListener("pointerup", (event) => {
    if (event.pointerType !== "mouse" && stage.classList.contains("idle")) return wake();
    if (event.button === 0) toggle(video);
  });

  drawPlay();
  drawSound();
  drawTime();
  drawScreen();
  wake();
  const stop = () => {
    clearTimeout(timer);
    flash.stop();
    document.removeEventListener("fullscreenchange", drawScreen);
    document.removeEventListener("keydown", wake);
  };
  return { el, stop, wake, offerNext };
}

function toggle(video) {
  if (video.paused) video.play().catch(() => {});
  else video.pause();
}

function pictureInPicture(video) {
  const going = document.pictureInPictureElement ? document.exitPictureInPicture() : video.requestPictureInPicture();
  going.catch(() => {});
}
