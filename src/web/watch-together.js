// Watch Together: this device in a watch party (`/watch-parties*`), played in step with the
// others in it. The server keeps the party (which file, where and whether it plays, at a
// version); each change here is sent against the version last seen, and every device hears of
// each change from the event stream's `watch_party` event and follows it. A change refused
// because another device got in first is dropped, and the newer state followed instead.
//
// Each device plays its own stream, with its own audio and subtitles. Anyone in the party plays,
// pauses and seeks; the host alone moves it to another file: a host who opens another episode
// takes the party there, and everyone else's player follows.
//
// - attachParty(s, where): the player's part, while it's open: follows the party when it plays
//   this file, sends this player's play, pause and seek; returns the Together panel's body.
// - pickUp(), partyNow(), joinForm(ctx): the party this device is in, and joining by code, for
//   the Watch parties page (watch-parties.js).
//
// Waiting for everyone: a player loading or buffering on the party's file says so, and a
// playing party pauses for it, playing on once everyone's ready (or after 30 seconds).

import { SignedOut, announce, api, h } from "/web/lib.js";
import { catchingUp, correct, partyClock, partySeek, placeToSend, startsIn, timed, watchPlayer } from "/web/party-clock.js";
import { guestsPart } from "/web/party-guests.js";
import { blocked, partyEnded, sayChange, sayParty, sayStart } from "/web/player-state.js";

// Changes close together go as one.
const SEND_AFTER_MS = 300;
// How long a followed change's own play, pause and seek events are left unsent.
const SETTLE_MS = 800;
const RETRY_MS = 15_000;
// The caps a host may hold guests' streams to, in bits a second; none is the first.
const CAPS = [
  [null, "As everyone's"],
  [4_000_000, "4 Mbps (720p)"],
  [8_000_000, "8 Mbps (1080p)"],
  [20_000_000, "20 Mbps (4K)"],
];

let party = null;
let me = null;
const clock = partyClock();
let startTimer = null;
let source = null;
let retry = null;
let following = 0;
let sendTimer = null;
// The open player: its state and the file it plays.
let player = null;
const watchers = new Set();

const changed = () => watchers.forEach((fn) => fn());

// The player page for the party's file.
export function partyHref(p) {
  return p.movie_id ? `#/play/${p.file_id}?movie=${p.movie_id}` : `#/play/${p.file_id}?series=${p.series_id}&season=${p.season}&episode=${p.episode}`;
}

// Opens or joins a watch party by `path` (`/parties/{id}/session…`) and follows it from now
// on, timed as starting one here is; the answer.
export async function followParty(path, body = {}) {
  const answer = await timed(clock, () => api(path, { method: "POST", body }));
  took(answer);
  return answer;
}

// The watch party this device is in, as last heard; null when none.
export function partyNow() {
  return party;
}

const hostHere = () => Boolean(party && me && party.host === me.username);

// This viewer's part in a party playing the open player's file: "host", "member", or null when
// not in one (for the next episode's card, player-next.js).
export function partyRole() {
  if (!onParty()) return null;
  return hostHere() ? "host" : "member";
}

// The host's countdown to the next episode, said to the server as it starts (`fileId` and how
// many seconds from now), so everyone's card counts with it; `fileId` null takes it back.
export function sayUpNext(fileId, seconds) {
  if (!onParty() || !hostHere()) return;
  const body = fileId === null ? { file_id: null, starts_at: null } : { file_id: fileId, starts_at: Math.round(clock.now() + seconds * 1000) };
  timed(clock, () => api(`/watch-parties/${party.id}/up-next`, { method: "PUT", body }))
    .then(took)
    .catch(() => {});
}

// What the party plays next and in how many seconds, as the host's player counts down; null
// when nothing is said. While the party is paused the count holds where it stood when it paused
// (`held`), as the host's does; the server moves the start on by the pause once it plays again.
export function partyUpNext() {
  if (!onParty() || !party.up_next) return null;
  const from = party.playing ? clock.now() : party.position_at;
  return { title: party.up_next.title, left: Math.max(0, Math.ceil((party.up_next.starts_at - from) / 1000)), held: !party.playing };
}

// The party's waits, what someone last did to it and its start after a pause, on the picture
// (player-state.js): as the party changes, and each second for the countdowns.
function sayOnPicture() {
  if (!player) return;
  const p = onParty() ? party : null;
  sayChange(player.s.state, p, clock);
  sayParty(player.s.state, p, clock);
  sayStart(player.s.state, p, clock);
}
const onParty = () => Boolean(party && player && Number(player.fileId) === party.file_id);

// An answer with a party and the server's clock.
function took(answer) {
  party = answer.party;
  listen();
  changed();
}

function ended(words) {
  party = null;
  waitingSaid = false;
  clearTimeout(waitTimer);
  clearTimeout(retry);
  clearTimeout(sendTimer);
  source?.close();
  source = null;
  announce(words);
  if (player) partyEnded(player.s.state, words);
  changed();
}

// Whether the viewer sought since the last change sent.
let sought = false;

// This player's state, as the server takes it: at the party's place unless the viewer sought.
function here() {
  const video = player.s.video;
  const position_ms = placeToSend(video, onParty() ? party : null, clock, sought);
  sought = false;
  return { file_id: Number(player.fileId), position_ms, playing: !video.paused };
}

// Plays the party where it plays; another file is gone to.
function follow(p) {
  if (!player) return;
  if (Number(player.fileId) !== p.file_id) {
    location.hash = partyHref(p);
    return;
  }
  const video = player.s.video;
  following++;
  try {
    clearTimeout(startTimer);
    if (correct(video, p, clock, player.s.log?.note) === "wait") {
      // A start set a moment ahead: played when it comes, with everyone.
      startTimer = setTimeout(() => party && follow(party), startsIn(p, clock));
    } else if (p.playing && video.paused) {
      video.play().catch(() => {
        player.s.status.textContent = "Press play to join in.";
        blocked(player.s.state, video);
      });
    }
    if (!p.playing && !video.paused) video.pause();
  } finally {
    setTimeout(() => following--, SETTLE_MS);
  }
}

// Each second while the party plays here: the player kept to it, by speed (see party-clock.js),
// each change noted in the playback report. Each minute, the clock asked afresh.
let ticks = 0;
function keepInStep() {
  ticks++;
  sayOnPicture();
  if (!onParty()) return;
  if (ticks % 60 === 0) timed(clock, () => api(`/watch-parties/${party.id}`)).catch(() => {});
  const video = player.s.video;
  if (!party.playing || video.paused || following) return;
  // A start still ahead: waited for as following does, so its pause isn't taken for this
  // viewer's own and sent.
  if (startsIn(party, clock) > 0) return follow(party);
  correct(video, party, clock, player.s.log?.note);
}

async function refresh() {
  if (!party) return;
  try {
    took(await timed(clock, () => api(`/watch-parties/${party.id}`)));
    follow(party);
  } catch (err) {
    if (err.status === 404) ended("The watch party has ended.");
  }
}

async function send(body = here()) {
  if (!party) return;
  try {
    took(await timed(clock, () => api(`/watch-parties/${party.id}`, { method: "PUT", body: { version: party.version, ...body } })));
    // The change as the server made it: a play starts with everyone, after the count. Its own
    // answer is the newest version, so the event stream won't bring it again.
    follow(party);
  } catch (err) {
    if (err.status === 409) return refresh();
    if (err.status === 404) return ended("The watch party has ended.");
    if (err instanceof SignedOut) return;
    announce(`Couldn't change the watch party: ${err.message}`);
  }
}

// Whether this player has said it's waiting, and the wait about to be said.
let waitingSaid = false;
let waitTimer = null;
// A stall this short isn't worth stopping everyone for.
const WAIT_AFTER_MS = 700;

async function sayWaiting(waiting) {
  if (!party || waiting === waitingSaid) return;
  waitingSaid = waiting;
  try {
    took(await timed(clock, () => api(`/watch-parties/${party.id}/waiting`, { method: "PUT", body: { waiting } })));
  } catch (err) {
    if (err.status === 404) ended("The watch party has ended.");
  }
}

// The player stalls, or opens before it can play: waited for, if the party plays (or already
// waits), unless it's catching up after a seek of its own. Ready again: no longer.
function stalled() {
  if (!onParty() || !(party.playing || party.held)) return;
  if (party.playing && catchingUp(player.s.video)) return;
  clearTimeout(waitTimer);
  waitTimer = setTimeout(() => sayWaiting(true), WAIT_AFTER_MS);
}
function ready() {
  clearTimeout(waitTimer);
  if (waitingSaid) sayWaiting(false);
}

// Play, pause or a seek here: sent, unless it's this player following (a seek of the party's
// own, however long it takes, or the player stepping over a gap).
function local(event) {
  if (!onParty() || following) return;
  if (event?.type === "seeked") {
    if (partySeek(player.s.video)) return;
    sought = true;
  }
  // Play while the party plays (the browser stopped it playing by itself, say) catches up.
  if (event?.type === "play" && party.playing) {
    player.s.status.textContent = "";
    return follow(party);
  }
  clearTimeout(sendTimer);
  sendTimer = setTimeout(send, SEND_AFTER_MS);
}

// The event stream, while in a party: a newer version is followed; its absence means it ended.
function listen() {
  if (source || !party) return;
  source = new EventSource("/api/v1/events");
  source.addEventListener("watch_party", (message) => {
    let parties;
    try {
      parties = JSON.parse(message.data);
    } catch {
      return;
    }
    if (!party) return;
    const now = parties.find((p) => p.id === party.id);
    if (!now) return ended("The watch party has ended.");
    const newer = now.version > party.version;
    if (now.version >= party.version) party = now;
    changed();
    if (newer && player) follow(now);
  });
  source.addEventListener("error", () => {
    if (source?.readyState !== EventSource.CLOSED) return;
    source = null;
    retry = setTimeout(listen, RETRY_MS);
  });
}

// The party this device is still in, after a reload.
export async function pickUp() {
  if (party) return;
  try {
    const mine = await api("/watch-parties");
    if (mine[0] && !party) {
      party = mine[0];
      await refresh();
      // A few samples to start from; the shortest round trip wins.
      for (let i = 0; i < 3; i++) await timed(clock, () => api(`/watch-parties/${party.id}`)).catch(() => {});
    }
  } catch {
    // Starting or joining still works.
  }
}

export function attachParty(s, ctx) {
  me = ctx.me ?? me;
  player = { s, fileId: s.fileId };
  const video = s.video;
  watchPlayer(video);
  const events = ["play", "pause", "seeked"];
  events.forEach((e) => video.addEventListener(e, local));
  video.addEventListener("waiting", stalled);
  video.addEventListener("canplay", ready);
  video.addEventListener("playing", ready);
  const body = h("div", { class: "together" });
  const loop = setInterval(keepInStep, 1000);
  const draw = () => body.replaceChildren(...panelBody(ctx).filter(Boolean));
  watchers.add(draw);
  watchers.add(sayOnPicture);
  draw();
  pickUp().then(() => {
    if (player?.s === s && onParty() && video.readyState < 3) stalled();
  });
  // Once the video can play: follow the party here, or, as its host, take it to this file.
  video.addEventListener(
    "canplay",
    async () => {
      await pickUp();
      if (!party || player?.s !== s) return;
      ready();
      if (onParty()) follow(party);
      else if (hostHere()) send({ file_id: Number(s.fileId), position_ms: 0, playing: !video.paused });
      changed();
    },
    { once: true },
  );
  // Others that follow whether this player keeps to a party (the Speed setting), until it stops.
  const followers = new Set();
  return {
    body,
    following: onParty,
    onChange(fn) {
      followers.add(fn);
      watchers.add(fn);
    },
    stop() {
      followers.forEach((fn) => watchers.delete(fn));
      events.forEach((e) => video.removeEventListener(e, local));
      video.removeEventListener("waiting", stalled);
      video.removeEventListener("canplay", ready);
      video.removeEventListener("playing", ready);
      ready();
      clearInterval(loop);
      clearTimeout(startTimer);
      if (video.playbackRate !== 1) video.playbackRate = 1;
      watchers.delete(draw);
      watchers.delete(sayOnPicture);
      if (player?.s === s) player = null;
    },
  };
}

function failed(err, said, ctx) {
  if (err instanceof SignedOut) return ctx.signedOut();
  said.textContent = err.message;
}

// Not in a watch party: open one of yours on what plays here. Making one, and joining someone
// else's, are on the Watch parties page.
function openPart(ctx) {
  const box = h("div", { class: "together" }, h("p", { class: "status" }, "Loading your watch parties…"));
  const page = () => h("a", { href: "#/together" }, "Watch parties");
  api("/parties")
    .then((parties) => {
      const mine = parties.filter((p) => p.you_made_it && !p.session);
      if (!mine.length) {
        box.replaceChildren(h("p", { class: "note" }, "Watch this with others in step, keeping your place together for next time: make a party under ", page(), ", then open it here. To join someone else's, see ", page(), "."));
        return;
      }
      const pick = h("select", { id: "party-pick" }, mine.map((p) => h("option", { value: String(p.id) }, p.name)));
      const cap = h("select", { id: "party-guest-cap" }, CAPS.map(([, label], i) => h("option", { value: String(i) }, label)));
      const said = h("p", { class: "note", role: "status" });
      const open = h("button", { type: "button" }, "Open the party here");
      open.addEventListener("click", async () => {
        open.disabled = true;
        const { file_id, position_ms } = here();
        try {
          const body = { file_id, position_ms, guest_max_bitrate: CAPS[Number(cap.value)][0] };
          took(await timed(clock, () => api(`/parties/${pick.value}/session`, { method: "POST", body })));
          announce(`${party.party?.name ?? "The party"} is open. Its code is ${party.code.split("").join(" ")}. Press play when everyone's in.`);
        } catch (err) {
          failed(err, said, ctx);
          open.disabled = false;
        }
      });
      box.replaceChildren(
        h("p", { class: "note" }, "Watch this with others in step: anyone in it can play, pause and seek, each with their own audio and subtitles, and the party keeps where you got to."),
        h("div", { class: "field" }, h("label", { for: pick.id }, "Party"), pick),
        h("div", { class: "field" }, h("label", { for: cap.id }, "Guests' quality"), cap),
        open,
        said,
        h("p", { class: "note" }, "To join someone else's, see ", page(), "."),
      );
    })
    .catch((err) => (err instanceof SignedOut ? ctx.signedOut() : box.replaceChildren(h("p", { class: "error" }, err.message))));
  return [box];
}

// The Together panel: opening one of your parties here; or the party's code, who's in it, its
// guests and links, leave and end.
function panelBody(ctx) {
  if (!party) return openPart(ctx);
  // Each person with what they are and how they are: host, you, catching up.
  const waits = party.waiting ?? [];
  const person = (name, notes, ...rest) =>
    h("li", {}, h("span", { class: "party-initial", "aria-hidden": "true" }, name.slice(0, 1).toUpperCase()), h("span", { class: "who" }, name, notes.length ? h("small", {}, notes.join(", ")) : null), ...rest);
  const members = party.members.map((m) => person(m.username, [m.username === party.host ? "host" : null, m.you ? "you" : null, waits.includes(m.username) ? "catching up" : null].filter(Boolean)));
  const leave = h("button", { type: "button", class: "quiet" }, "Leave");
  leave.addEventListener("click", async () => {
    await api(`/watch-parties/${party.id}/leave`, { method: "POST" }).catch(() => {});
    ended("You left the watch party. The video goes on here.");
  });
  const end = hostHere() || me?.is_admin ? h("button", { type: "button", class: "quiet" }, "End for everyone") : null;
  end?.addEventListener("click", async () => {
    await api(`/watch-parties/${party.id}`, { method: "DELETE" }).catch(() => {});
    ended("You ended the watch party for everyone.");
  });
  return [
    party.party ? h("p", {}, h("a", { href: `#/together/${party.party.id}` }, party.party.name)) : null,
    h("p", { class: "party-code-line" }, "Code ", h("strong", { class: "party-code" }, party.code)),
    h("p", { class: "note" }, onParty() ? "Others join with this code under Watch parties." : h("a", { href: partyHref(party) }, "Back to what the party is watching")),
    h("h3", {}, "In the party"),
    h("ul", { class: "party-people" }, members),
    guestsPart(ctx, party, person, refresh),
    h("div", { class: "form-actions" }, leave, end),
  ];
}

// Joining with a code: the party's file opens and plays where the party is.
export function joinForm(ctx) {
  const input = h("input", { id: "party-code", autocomplete: "off", spellcheck: "false", maxlength: "9", placeholder: "ABC123" });
  const said = h("p", { class: "note", role: "status" });
  const form = h("form", { class: "search-row", novalidate: true }, h("label", { for: input.id }, "Join with a code"), input, h("button", { type: "submit", class: "quiet" }, "Join"));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      took(await timed(clock, () => api("/watch-parties/join", { method: "POST", body: { code: input.value } })));
      announce(`Joined ${party.host}'s watch party`);
      location.hash = partyHref(party);
    } catch (err) {
      failed(err, said, ctx);
    }
  });
  return h("div", {}, form, said);
}
