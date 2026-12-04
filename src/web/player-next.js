// What floats over the picture, and the episodes around the one playing: Skip recap, intro,
// credits and preview while those parts play (skip-buttons.js); links to the previous and next episode beside
// the player's options; and "Next episode in 10" over the picture once the credits start (or
// 20 seconds from the end when the episode has no credits marked), which starts the next one
// when it reaches nothing, with Play now and Cancel. Cancelling keeps it away for this episode.
// The user's playback preferences set the countdown's length, or turn it off: the card then
// offers the next episode without starting it. With automatic skipping on, the intro and
// preview are passed over by themselves, once a play; the credits never are, nor an opening the
// user hasn't heard yet. The recap follows the user's own way with recaps (recap-skip.js).

import { announce, api, episodeLabel, h } from "/web/lib.js";
import { nearEpisode, nextBySkipping } from "/web/filler-skip.js";
import { atEnd } from "/web/party-intent.js";
import { DEFAULT_PLAYBACK, preferences, skipButtons as skipButtonsWith } from "/web/skip-buttons.js";
import { episodeCode } from "/web/watch-play.js";
import { partyNow, partyRole, partyUpNext, sayUpNext } from "/web/watch-together.js";

// Without credits marked, the card comes this long before the end.
const NO_CREDITS_SECONDS = 20;
// The next episode is asked for again this long before the card comes.
const ASK_AHEAD_SECONDS = 15;

// `where`: { seriesId, seasonNumber, episodeNumber, season, episode, title } for the episode
// playing; season and title are what the server said about them, null for a movie.

// The episode with a file just after (or before) this one, crossing into the next (or
// previous) season with one. Going forward while `skipping`, filler is passed over
// (filler-skip.js), on into a later season when the rest of this one is filler.
async function neighbour(where, later, skipping = false) {
  const { seriesId, seasonNumber, episodeNumber, season, episode, title } = where;
  if (!seriesId || !episode) return null;
  const here = nearEpisode(season.episodes, episodeNumber, later, skipping);
  if (here) return { season: seasonNumber, episode: here };
  const seasons = (title?.seasons ?? []).filter((s) => (later ? s.season > seasonNumber : s.season < seasonNumber) && s.available > 0);
  for (const other of later ? seasons : seasons.reverse()) {
    const there = await api(`/series/${seriesId}/seasons/${other.season}`);
    const found = nearEpisode(there.episodes, null, later, skipping);
    if (found) return { season: other.season, episode: found };
  }
  return null;
}

// Whether filler is skipped in the series playing: in a watch party, as the party's own switch
// says (set by whoever made it; a session started on its own has none), as the next episode
// is everyone's; otherwise as the viewer's own, asked only of a series with filler data.
function skipsFiller(where) {
  if (partyRole() !== null) return Promise.resolve(Boolean(partyNow()?.party?.skip_filler));
  if (!where.title?.filler_source) return Promise.resolve(false);
  return api(`/me/skip-filler/series/${where.seriesId}`)
    .then((state) => Boolean(state.skip_filler))
    .catch(() => false);
}

// The Skip buttons (skip-buttons.js), "for everyone" while this viewer is in a watch party.
export function skipButtons(video, segments, fileId) {
  return skipButtonsWith(video, segments, fileId, { together: () => partyRole() !== null });
}

// Where an episode found by `neighbour` plays.
export function episodeHref(seriesId, n) {
  return `#/play/${n.episode.files[0].id}?series=${seriesId}&season=${n.season}&episode=${n.episode.episode}`;
}

// The next episode, for the control bar's Next, the N key and Up next: `after`, a promise of
// it (null when there's none); the next that isn't filler for someone who skips it. Each read
// of `after` asks again whether filler is skipped, so a watch party's switch holds for every
// episode it moves on to, though the player opens before it's known the party plays here.
export function episodeLinks(where) {
  if (!where.seriesId || !where.episode) return { after: Promise.resolve(null) };
  const next = nextBySkipping((skipping) => neighbour(where, true, skipping));
  return {
    get after() {
      return skipsFiller(where).then(next).catch(() => null);
    },
  };
}

// The card over the picture offering the next episode, and the panel under it that says
// "Finished" when there's none. `links` is episodeLinks'; the next episode is asked for again as
// the card's moment nears, so it's chosen as things stand then. Returns { card, panel, cancel }:
// `cancel` stops a countdown on leaving.
export function upNextPanel(video, where, links, { ctx, report, backHref, heading, credits }) {
  const card = h("div", { class: "up-next-card", hidden: true, role: "group", "aria-label": "Up next" });
  const panel = h("div", { class: "up-next" });
  const s = { next: null, href: null, timer: null, prefs: DEFAULT_PLAYBACK, left: DEFAULT_PLAYBACK.countdown_seconds, dismissed: false, ctx };
  preferences(video).then((prefs) => {
    s.prefs = prefs;
    if (!s.timer) s.left = prefs.countdown_seconds;
  });
  // Asked when the player opens, and again once each time the card's moment nears; offered
  // only once that answer is in (`fresh`).
  const ask = () =>
    links.after.then((next) => {
      s.next = next;
      s.href = next ? episodeHref(where.seriesId, next) : null;
    });
  ask();
  let asked = null;
  const startsAt = () => {
    const end = Number.isFinite(video.duration) ? video.duration : Infinity;
    return credits?.start_seconds ?? end - NO_CREDITS_SECONDS;
  };
  const stop = () => {
    clearInterval(s.timer);
    s.timer = null;
  };
  const hide = () => {
    stop();
    card.hidden = true;
  };
  video.addEventListener("timeupdate", () => {
    if (video.currentTime < startsAt() - ASK_AHEAD_SECONDS) asked = null;
    else if (!asked) {
      const now = { fresh: false };
      now.done = ask().finally(() => (now.fresh = true));
      asked = now;
    }
    if (!s.next || s.dismissed) return;
    if (video.currentTime >= startsAt()) {
      if (card.hidden && asked?.fresh) offer(card, s, hide, false);
    } else if (!card.hidden) {
      // Gone back before the credits: put it away until they come round again, and the host's
      // countdown with it, which everyone's card shows.
      hide();
      s.left = s.prefs.countdown_seconds;
      if (partyRole() === "host") sayUpNext(null);
    }
  });
  video.addEventListener("ended", async () => {
    report();
    await (asked ?? { done: ask() }).done;
    if (!ctx.current()) return;
    if (s.next && !s.dismissed) {
      if (card.hidden) offer(card, s, hide, true);
      else card.querySelector("a")?.focus();
      return;
    }
    if (!s.next) panel.replaceChildren(h("p", {}, "Finished. ", h("a", { href: backHref }, `Back to ${heading}`)));
  });
  video.addEventListener("play", () => panel.replaceChildren());
  return { card, panel, cancel: stop };
}

// The next episode's still and name, at the top of its card.
function nextHead(next, label) {
  const code = episodeCode(next.season, next.episode.episode);
  return [
    next.episode.still ? h("img", { class: "up-next-still", src: next.episode.still, alt: "", loading: "lazy" }) : null,
    h("p", { class: "up-next-label" }, ...label),
    h("p", { class: "up-next-title" }, [code, next.episode.name].filter(Boolean).join(" · ")),
  ].filter(Boolean);
}

// Fills the card with the next episode, Play now and Watch credits, says so, and counts down
// while the video plays (or at once when it has ended). `ended` moves focus to Play now: the
// picture has stopped, so nothing is taken from someone watching. With auto-play off, the card
// offers the next episode and counts nothing. In a watch party only the host starts it, for
// everyone; the others are told so, with no countdown of their own (they see the host's, from
// the party's `up_next`).
function offer(card, s, hide, ended) {
  const role = partyRole();
  if (role === "member") return offerToMember(card, s, hide);
  if (!s.prefs.autoplay_next) return offerWithoutCountdown(card, s, hide, ended);
  const { next } = s;
  const everyone = role === "host" ? " for everyone" : "";
  const seconds = h("span", {}, String(s.left));
  const playNow = h("a", { class: "button", href: s.href }, `Play now${everyone}`);
  const cancel = h("button", { type: "button", class: "quiet" }, "Watch credits");
  cancel.addEventListener("click", () => {
    s.dismissed = true;
    hide();
    if (role === "host") sayUpNext(null);
    announce("The next episode won't start by itself.");
  });
  card.replaceChildren(...nextHead(next, [h("span", { class: "visually-hidden" }, "Up next. "), `Next episode${everyone} in `, seconds]), h("p", { class: "actions" }, playNow, cancel));
  card.hidden = false;
  if (ended) playNow.focus();
  // Everyone in the party counts down with the host.
  if (role === "host") sayUpNext(next.episode.files[0].id, s.left);
  announce(`Up next: ${episodeLabel(next.season, next.episode.episode, next.episode.name)}. It starts in ${s.left} seconds.`);
  const video = card.closest(".stage")?.querySelector("video");
  s.timer = setInterval(() => {
    if (!s.ctx.current()) return hide();
    // Counts only while the picture moves, or once it has ended or stopped at its end (a party
    // paused there by someone's seek to the end, whose player says it paused, not ended).
    if (video && video.paused && !video.ended && !atEnd(video.currentTime * 1000, video.duration)) return;
    s.left -= 1;
    seconds.textContent = String(Math.max(s.left, 0));
    if (s.left <= 0) {
      hide();
      location.hash = s.href;
    }
  }, 1000);
}

// For someone in a party who isn't its host: what's next, that the host starts it for everyone,
// and a way to close the card; nothing that takes them there alone. The host's count stops
// while the party is paused, and goes on with it.
function offerToMember(card, s, hide) {
  const close = h("button", { type: "button", class: "quiet" }, "Watch credits");
  close.addEventListener("click", () => {
    s.dismissed = true;
    hide();
  });
  // The host's countdown, once their player has said it; read only, as only the host moves on.
  const note = h("p", { class: "up-next-note" });
  const count = () => {
    const said = partyUpNext();
    const words = !said ? "The host starts it for everyone." : said.held ? `Paused. The host starts it for everyone ${said.left} s after the party plays again.` : `The host starts it for everyone in ${said.left} s.`;
    if (note.textContent !== words) note.textContent = words;
  };
  count();
  s.timer = setInterval(count, 1000);
  card.replaceChildren(...nextHead(s.next, ["Up next"]), note, h("p", { class: "actions" }, close));
  card.hidden = false;
  announce(`Up next: ${episodeLabel(s.next.season, s.next.episode.episode, s.next.episode.name)}. The host starts it for everyone.`);
}

// The card with the next episode and a way to close it, and no countdown.
function offerWithoutCountdown(card, s, hide, ended) {
  const { next } = s;
  const play = h("a", { class: "button", href: s.href }, partyRole() === "host" ? "Next episode for everyone" : "Next episode");
  const close = h("button", { type: "button", class: "quiet" }, "Close");
  close.addEventListener("click", () => {
    s.dismissed = true;
    hide();
  });
  card.replaceChildren(...nextHead(next, ["Up next"]), h("p", { class: "actions" }, play, close));
  card.hidden = false;
  if (ended) play.focus();
  announce(`Up next: ${episodeLabel(next.season, next.episode.episode, next.episode.name)}.`);
}
