// The player's icons, music's and video's alike: icon(name) draws one, iconButton(...) a button
// with one and a label. Kept apart from the music player, so a page that only plays video (a
// watch party guest's) loads nothing of music's.
//
// Icons are SVG, which look the same everywhere (glyphs turn into emoji on some phones), and
// say nothing to screen readers: their buttons have labels.

import { h } from "/web/lib.js";

// Filled shapes, then line drawings (drawn with the stroke).
const FILLED = {
  previous: "M6 5h2v14H6zM9.5 12 18 5v14z",
  play: "M7 4.5v15L19.5 12z",
  pause: "M6.5 5h4v14h-4zM13.5 5h4v14h-4z",
  next: "M16 5h2v14h-2zM14.5 12 6 19V5z",
  stop: "M6.5 6.5h11v11h-11z",
  more: "M5 10.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3zm7 0a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3zm7 0a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3z",
  liked: "M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7a4.3 4.3 0 0 1 7.5 2.8C19.5 15.4 12 20 12 20z",
};
const LINES = {
  shuffle: "M3 7h4l10 10h4M3 17h4l3-3m4-4 3-3h4M18 4l3 3-3 3M18 14l3 3-3 3",
  repeat: "M4 11V9a2 2 0 0 1 2-2h13M16 4l3 3-3 3M20 13v2a2 2 0 0 1-2 2H5M8 20l-3-3 3-3",
  "repeat-one": "M4 11V9a2 2 0 0 1 2-2h13M16 4l3 3-3 3M20 13v2a2 2 0 0 1-2 2H5M8 20l-3-3 3-3M11 11l1.5-1v4.5",
  queue: "M4 6h12M4 12h12M4 18h7M16 15l5 3-5 3z",
  infinity: "M12 12c-2-2.7-3.6-4-5.5-4a4 4 0 0 0 0 8c1.9 0 3.5-1.3 5.5-4zm0 0c2 2.7 3.6 4 5.5 4a4 4 0 0 0 0-8c-1.9 0-3.5 1.3-5.5 4z",
  lyrics: "M5 4h14a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-9l-4 4v-4H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 8h8M8 12h5",
  volume: "M4 9v6h4l5 4V5L8 9zM16.5 8.5a5 5 0 0 1 0 7M19 6a8.5 8.5 0 0 1 0 12",
  muted: "M4 9v6h4l5 4V5L8 9zM17 9l5 6M22 9l-5 6",
  up: "M6 15l6-6 6 6",
  down: "M6 9l6 6 6-6",
  close: "M6 6l12 12M18 6 6 18",
  like: "M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7a4.3 4.3 0 0 1 7.5 2.8C19.5 15.4 12 20 12 20z",
  // For Watch: stepping between picks and rows, and My List.
  left: "M15 6l-6 6 6 6",
  right: "M9 6l6 6-6 6",
  plus: "M12 5v14M5 12h14",
  check: "M5 12.5l4.5 4.5L19 7",
  info: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM12 11v5.5M12 7.75v.01",
  // An eye struck through: left out of your stats.
  hide: "M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6zM4 4l16 16",
  // For the video player's controls.
  back: "M8 3 4 7l4 4M4 7h10a6 6 0 0 1 0 12h-3",
  forward: "M16 3l4 4-4 4M20 7H10a6 6 0 0 0 0 12h3",
  subtitles: "M3 5h18v14H3zM6.5 11h4M13.5 11h4M6.5 15h6M15.5 15h2",
  audio: "M4 10v4M8 7v10M12 4v16M16 8v8M20 11v2",
  settings: "M4 7h9M17 7h3M15 5v4M4 17h3M11 17h9M9 15v4",
  pip: "M3 5h18v14H3zM12 12h6v4h-6z",
  // Watching together: two people.
  together: "M12 8a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM3 20c0-3.3 2.7-6 6-6s6 2.7 6 6M15.5 5.2a3 3 0 0 1 0 5.6M17 14.2c2.4.6 4 2.9 4 5.8",
  fullscreen: "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5",
  share: "M12 15V4M8 7.5 12 3.5l4 4M6 11H5v9h14v-9h-1",
  "exit-fullscreen": "M9 4v5H4M15 4v5h5M20 15h-5v5M4 15h5v5",
};

export function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  if (LINES[name]) svg.setAttribute("class", "lines");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", FILLED[name] ?? LINES[name]);
  svg.append(path);
  return svg;
}

export function iconButton(name, label, onclick, extra = "") {
  return h("button", { type: "button", class: `icon ${extra}`.trim(), "aria-label": label, title: label, onclick }, icon(name));
}
