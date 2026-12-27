// Your Replay (#/replay, `?year=2028` for one year): the year as a story of cards over the
// artwork of what you watched, read and heard most (replay-cards.js), once a year. It opens on
// 1 December, counts up to the end of the year, and stays to look back at afterwards.
//
// A press on the stage's right side goes on and on its left side back, as the arrow keys do;
// the buttons under it do the same for everyone else. It plays by itself only when asked to.
//
// replayNotice() is Home's line saying the year's Replay is ready, while it's the season and it
// hasn't been opened or put away in this browser.

import { drawnArt } from "/web/drawn-art.js";
import { icon } from "/web/icons.js";
import { SignedOut, api, h, show } from "/web/lib.js";
import { emptyState, failed, placeholders } from "/web/page-parts.js";
import { cardKeys, cardOf } from "/web/replay-cards.js";
import { offerPicture } from "/web/replay-picture.js";
import { clockQuery, replayInSeason, replayOpens, replayYear } from "/web/stats-figures.js";

const EACH_MS = 7000;
// A question gets longer.
const GUESS_MS = 14_000;
const STORE = "melete.replay-seen";

const seen = (year) => {
  try {
    if (year) localStorage.setItem(STORE, String(year));
    return Number(localStorage.getItem(STORE));
  } catch {
    return 0;
  }
};

function ask(year) {
  const [from, to] = [year - 1, year + 1].map((y) => Math.floor(new Date(y, 0, 1) / 1000));
  return api(`/me/replay?${new URLSearchParams({ year: String(year), story: "everything", ...clockQuery(from, to) })}`);
}

export async function replayPage(params, ctx) {
  const now = new Date();
  const asked = Number(params.get("year"));
  const title = h("h1", {}, "Your Replay");
  show("Your Replay", title, placeholders("your Replay", { kind: "lines" }));
  let story;
  try {
    story = await ask(asked && replayOpens(asked, now) ? asked : replayYear(now));
    // The last open year may hold nothing while an earlier one does.
    const latest = story.years.filter((y) => replayOpens(y, now)).at(-1);
    if (!asked && !story.cards.length && latest && latest !== story.year) story = await ask(latest);
  } catch (err) {
    if (err instanceof SignedOut) throw err;
    if (ctx.current()) show("Your Replay", title, failed("your Replay", err, () => replayPage(params, ctx)));
    return;
  }
  if (!ctx.current()) return;
  const years = story.years.filter((y) => replayOpens(y, now));
  const others = years.length > 1 || (years.length && !years.includes(story.year)) ? yearLinks(years, story.year) : null;
  const keys = cardKeys(story);
  if (!keys.length) {
    const sentence = replayOpens(now.getFullYear(), now)
      ? `There isn't enough in ${story.year} for a Replay: it takes an hour of anything you watch, read or listen to here.`
      : `Your ${now.getFullYear()} Replay opens on 1 December. Everything you watch, read and listen to here until then counts.`;
    show("Your Replay", title, others, emptyState(sentence, { href: "#/stats", label: "See your stats" }));
    return;
  }
  seen(story.year);
  title.textContent = `Your ${story.year} Replay`;
  const played = {};
  const stage = h("div", { class: "replay-stage", role: "group", "aria-roledescription": "story", "aria-label": title.textContent });
  let at = 0;
  let auto = false;
  let timer = null;

  const back = h("button", { type: "button", class: "quiet" }, "Back");
  const next = h("button", { type: "button" }, "Next");
  const playing = h("button", { type: "button", class: "quiet" }, "Play");
  const whole = document.fullscreenEnabled ? h("button", { type: "button", class: "icon filled tip-end", "aria-label": "Full screen" }, icon("fullscreen")) : null;
  const share = h("button", { type: "button", class: "icon filled tip-end", "aria-label": "Make a picture of this card" }, icon("share"));
  const controls = h("div", { class: "replay-controls" }, back, next, playing, share, whole);
  const box = h("div", { class: "replay" }, stage, controls, others);

  // The card being shown, as the stage's three layers.
  const layers = () => {
    const key = keys[at];
    const { name, wide, picture, nodes } = cardOf(key, story, played);
    const src = picture?.poster ?? picture?.cover ?? picture?.portrait;
    const behind = src ? h("img", { src, alt: "" }) : drawnArt(picture?.title ?? picture?.name ?? String(story.year));
    return [
      h("div", { class: "replay-behind", "aria-hidden": "true" }, behind),
      h("div", { class: "replay-progress", "aria-hidden": "true" }, keys.map((_, i) => h("span", { class: i < at ? "done" : i === at ? "now" : null }))),
      h("div", { class: `replay-card ${wide ?? ""}`.trim(), "data-card": key, role: "group", "aria-live": "polite", "aria-label": `${name}, ${at + 1} of ${keys.length}` }, nodes),
    ];
  };
  const draw = () => {
    clearTimeout(timer);
    const time = keys[at] === "guess" ? GUESS_MS : EACH_MS;
    stage.className = `replay-stage${auto ? " auto" : ""}`;
    stage.style.setProperty("--card-time", `${time}ms`);
    stage.replaceChildren(...layers());
    // A question isn't one to pass on.
    share.hidden = keys[at] === "guess";
    back.disabled = at === 0;
    next.textContent = at === keys.length - 1 ? "Restart" : "Next";
    playing.textContent = auto ? "Pause" : "Play";
    if (auto) timer = setTimeout(() => (at < keys.length - 1 ? go(at + 1) : stop()), time);
  };
  const go = (to) => {
    if (to < 0) return;
    at = to >= keys.length ? 0 : to;
    if (at === 0) delete played.guess;
    // The button pressed may be Back on the first card, which it can't be any more.
    const onBack = document.activeElement === back;
    draw();
    if (onBack && back.disabled) next.focus();
  };
  const stop = () => {
    auto = false;
    draw();
  };
  back.addEventListener("click", () => go(at - 1));
  next.addEventListener("click", () => go(at + 1));
  playing.addEventListener("click", () => {
    auto = !auto;
    draw();
  });
  share.addEventListener("click", () => {
    if (auto) stop();
    const name = cardOf(keys[at], story, played).name;
    offerPicture({ name, year: story.year, make: () => h("div", { class: "replay-stage" }, layers()) });
  });
  whole?.addEventListener("click", () => (document.fullscreenElement ? document.exitFullscreen() : box.requestFullscreen()).catch(() => {}));
  stage.addEventListener("click", (event) => {
    if (event.target.closest("button, a")) return;
    const { left, width } = stage.getBoundingClientRect();
    const onward = event.clientX - left > width * 0.35;
    if (onward && at === keys.length - 1) return;
    go(at + (onward ? 1 : -1));
  });
  const onKey = (event) => {
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey || event.target.closest?.("input, select, textarea, dialog")) return;
    const by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!by || at + by >= keys.length) return;
    event.preventDefault();
    go(at + by);
  };
  // Out of sight, it waits.
  const onHide = () => document.hidden && auto && stop();
  document.addEventListener("keydown", onKey);
  document.addEventListener("visibilitychange", onHide);
  ctx.onLeave(() => {
    clearTimeout(timer);
    document.removeEventListener("keydown", onKey);
    document.removeEventListener("visibilitychange", onHide);
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  });
  draw();
  show(title.textContent, title, box);
}

function yearLinks(years, current) {
  return h(
    "nav",
    { class: "tabs", "aria-label": "Year" },
    [...years].reverse().map((y) => h("a", { href: `#/replay?year=${y}`, "aria-current": y === current ? "page" : null }, String(y))),
  );
}

// Home's line about the year's Replay, or null out of season. It shows once the server says
// there's a story to tell.
export function replayNotice(now = new Date()) {
  const year = replayInSeason(now);
  if (!year || seen() >= year) return null;
  const later = h("button", { type: "button", class: "quiet" }, "Not now");
  const box = h(
    "aside",
    { class: "replay-notice", "aria-label": "Your Replay", hidden: true },
    h("p", {}, `Your ${year} Replay is ready.`),
    h("div", { class: "row-actions" }, h("a", { class: "button quiet", href: `#/replay?year=${year}` }, "Play it"), later),
  );
  later.addEventListener("click", () => {
    seen(year);
    box.remove();
    document.getElementById("main").focus({ preventScroll: true });
  });
  ask(year).then(
    (story) => (box.hidden = !story.cards.length),
    () => {},
  );
  return box;
}
