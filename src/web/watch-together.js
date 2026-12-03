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
// playing party pauses for it, playing on once everyone's ready (or after 30 seconds). One
// loading into a party already under way (a reload) catches up by itself unless it's slow.

import { SignedOut, announce, api, h } from "/web/lib.js";
import { catchingUp, correct, expected, partyClock, partySeek, placeToSend, startsIn, timed, wasAsked, watchPlayer } from "/web/party-clock.js";
import { LOWER_AFTER_WAIT_MS, MISMATCH_CHECKS, browsersOwn, followed, holdBudget, mismatch, ours, pageHidden, press, toSend, waitAfter } from "/web/party-intent.js";
import { joinFormWith, panelBody } from "/web/party-panel.js";
import { blocked, partyEnded, sayBehind, sayChange, sayParty, sayStart } from "/web/player-state.js";

// Changes close together go as one.
const SEND_AFTER_MS = 300;
// How long after following a change the player is left to settle before it is corrected.
const SETTLE_MS = 800;
const RETRY_MS = 15_000;
// The longest a new source of the file playing goes unwaited for as it catches up.
const READY_MOST_MS = 10_000;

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
  intent = null;
  made = [];
  clearTimeout(waitTimer);
  clearTimeout(lowerTimer);
  clearTimeout(retry);
  clearTimeout(sendTimer);
  source?.close();
  source = null;
  announce(words);
  if (player) partyEnded(player.s.state, words);
  changed();
}

// What the viewer pressed, not sent yet (party-intent.js); the plays and pauses this player is
// about to hear of its own making, following the party; sends under way; checks in a row that
// found the player playing or paused unlike the party; whether the browser wants a press to play.
let intent = null;
let made = [];
let sending = Promise.resolve();
let inFlight = 0;
let mismatches = 0;
let blockedPlay = false;

// This player's state, as the server takes it: at the party's place while it plays here.
function here() {
  const video = player.s.video;
  const position_ms = placeToSend(video, onParty() ? party : null, clock, false);
  return { file_id: Number(player.fileId), position_ms, playing: !video.paused };
}

// Plays the party where it plays; another file is gone to.
function follow(p) {
  if (!player) return;
  if (Number(player.fileId) !== p.file_id) {
    // The host's own move to this file still on its way: not followed back to the one before.
    if (movingTo === Number(player.fileId)) return;
    location.hash = partyHref(p);
    return;
  }
  const video = player.s.video;
  const was = video.paused;
  following++;
  try {
    clearTimeout(startTimer);
    if (correct(video, p, clock, player.s.log?.note) === "wait") {
      // A start set a moment ahead: played when it comes, with everyone.
      startTimer = setTimeout(() => party && follow(party), startsIn(p, clock));
    } else if (p.playing && video.paused) {
      video.play().catch((err) => {
        // Only the browser's refusal asks for a press; a play cut short by a new source isn't one.
        if (err?.name !== "NotAllowedError" || !player) return;
        blockedPlay = true;
        player.s.status.textContent = "Press play to join in.";
        blocked(player.s.state, video);
      });
    }
    if (!p.playing && !video.paused) video.pause();
  } finally {
    // The play or pause this makes is heard as the player's own, not the viewer's.
    made = followed(made, was, video.paused, Date.now());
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
  if (ticks % 60 === 0) checkParty();
  const video = player.s.video;
  // Ready again after a new source once it has data and is with the party, or after a while.
  const inStep = video.readyState >= 2 && (!party.playing || Math.abs(expected(party, clock) - video.currentTime) < 1);
  if (!player.ready && (inStep || Date.now() - player.loadedAt > READY_MOST_MS)) player.ready = true;
  if (repaired(video)) return;
  if (!party.playing || video.paused || following) return;
  // A start still ahead: waited for as following does, so its pause isn't taken for this
  // viewer's own and sent.
  if (startsIn(party, clock) > 0) return follow(party);
  correct(video, party, clock, player.s.log?.note);
}

// A player playing while the party is paused, or paused while it plays, with nothing pressed
// waiting to go (a press refused for another's, say): put as the party is, on the second check
// in a row that finds it so.
function repaired(video) {
  const pending = Boolean(intent) || inFlight > 0 || following > 0;
  const kind = mismatch({ partyPlaying: party.playing, startsInMs: startsIn(party, clock), paused: video.paused, ended: video.ended, pending, blocked: blockedPlay, loading: video.readyState < 1, hidden: pageHidden() });
  mismatches = kind ? mismatches + 1 : 0;
  if (mismatches < MISMATCH_CHECKS) return false;
  mismatches = 0;
  follow(party);
  return true;
}

// Each minute: the clock asked afresh, a change the event stream missed followed, and a party
// gone (ended while this device was offline) said.
function checkParty() {
  const id = party.id;
  timed(clock, () => api(`/watch-parties/${id}`))
    .then((answer) => {
      if (party?.id !== id || answer.party.version <= party.version) return;
      took(answer);
      follow(party);
    })
    .catch((err) => err.status === 404 && party?.id === id && ended("The watch party has ended."));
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

// What was pressed, sent once the presses close together are in, one send after another so each
// goes against the version the one before made. Nothing goes when the party already is as
// pressed: the player follows it.
function send() {
  inFlight++;
  sending = sending.then(sendPressed).finally(() => inFlight--);
  return sending;
}
async function sendPressed() {
  const pressed = intent;
  intent = null;
  if (!party || !player || !onParty()) return;
  // A play or pause that isn't a seek goes from the party's place: where it plays now, or where
  // it was paused.
  const body = toSend(pressed, party, party.playing ? placeToSend(player.s.video, party, clock, false) : party.position_ms);
  if (!body) return follow(party);
  await put({ file_id: Number(player.fileId), ...body });
}

// `moving`: the host taking the party to another file, which a press on the file before (Skip
// credits as the next episode starts, say) mustn't undo: refused for it, it's made again
// against the newer version, rather than the player following the party back.
// The file the host is taking the party to, until the party plays it.
let movingTo = null;

async function put(body, moving = false) {
  if (!party) return;
  try {
    for (let tries = moving ? 3 : 1; ; tries--) {
      try {
        took(await timed(clock, () => api(`/watch-parties/${party.id}`, { method: "PUT", body: { version: party.version, ...body } })));
        break;
      } catch (err) {
        if (err.status !== 409 || tries <= 1) throw err;
        took(await timed(clock, () => api(`/watch-parties/${party.id}`)));
      }
    }
    if (moving) movingTo = null;
    // The change as the server made it: a play starts with everyone, after the count. Its own
    // answer is the newest version, so the event stream won't bring it again.
    follow(party);
  } catch (err) {
    if (moving) movingTo = null;
    if (err.status === 409) return refresh();
    if (err.status === 404) return ended("The watch party has ended.");
    if (err instanceof SignedOut) return;
    announce(`Couldn't change the watch party: ${err.message}`);
  }
}

// Whether this player has said it's waiting, and the wait about to be said.
let waitingSaid = false;
let waitTimer = null;

let lowerTimer = null;

async function sayWaiting(waiting) {
  if (!party || waiting === waitingSaid) return;
  waitingSaid = waiting;
  clearTimeout(lowerTimer);
  // Waited for a while: Auto lowers this player's stream (party-intent.js says why).
  if (waiting) lowerTimer = setTimeout(() => waitingSaid && player?.s.auto?.stalled(), LOWER_AFTER_WAIT_MS);
  try {
    took(await timed(clock, () => api(`/watch-parties/${party.id}/waiting`, { method: "PUT", body: { waiting } })));
  } catch (err) {
    if (err.status === 404) ended("The watch party has ended.");
  }
}

// The player stalls ("stall"), or opens before it can play ("load"): waited for, if the party
// plays (or already waits), unless it's catching up after a seek of its own; a load into a party
// under way only when it's slow (waitAfter, party-intent.js); a stall only while this player's
// stalls haven't held the party too often (holdBudget), after which it catches up by itself.
// Ready again: no longer.
const holds = holdBudget();
function stalled(reason) {
  if (!onParty() || !(party.playing || party.held)) return;
  if (party.playing && catchingUp(player.s.video)) return;
  clearTimeout(waitTimer);
  waitTimer = setTimeout(() => (reason !== "stall" || waitingSaid || holds.wait(Date.now()) ? sayWaiting(true) : sayBehind(player?.s.state)), waitAfter(reason, expected(party, clock)));
}
// A new source of this file (another quality or audio track, the viewer's own) isn't waited
// for: it catches up by itself once it plays.
const onWaiting = () => player?.ready && stalled("stall");
function ready() {
  clearTimeout(waitTimer);
  clearTimeout(lowerTimer);
  if (waitingSaid) sayWaiting(false);
}

// Play, pause or a seek here: kept as pressed (party-intent.js) and sent, unless it's this
// player's own (a seek of the party's, however long it takes, the player stepping over a gap,
// or a play or pause made following the party). Nothing is ignored for coming close after a
// change.
function local(event) {
  if (!onParty()) return;
  const video = player.s.video;
  const kind = event?.type === "seeked" ? "seek" : event?.type;
  if (kind === "seek") {
    // Before it's ready a seek is the player's own start, unless its viewer asked (Skip intro
    // as the next episode opens).
    const asked = wasAsked(video);
    if (partySeek(video) || (!player.ready && !asked)) return;
  } else {
    const heard = ours(made, kind, Date.now());
    made = heard.list;
    // A new source pauses the player as it goes in: not the viewer's pause.
    if (heard.ours || browsersOwn(kind, video) || (kind === "pause" && !player.ready)) return;
  }
  if (kind === "play") blockedPlay = false;
  // Play while the party plays, with nothing else pressed (the browser stopped it playing by
  // itself, say), catches up.
  if (kind === "play" && party.playing && !intent) {
    player.s.status.textContent = "";
    return follow(party);
  }
  intent = press(intent, kind, { at: kind === "seek" ? Math.round(video.currentTime * 1000) : null, file: Number(player.fileId) });
  clearTimeout(sendTimer);
  sendTimer = setTimeout(send, SEND_AFTER_MS);
}

// The event stream, while in a party: a newer version is followed; its absence means it ended.
function listen() {
  if (source || !party) return;
  source = new EventSource("/api/v1/events");
  // Opened again after a drop: what was missed is asked for, a party gone said (a stream that
  // opens with this device in no party says nothing of it).
  let opened = false;
  source.addEventListener("open", () => {
    if (opened) refresh();
    opened = true;
  });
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
    refresh();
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
  // `ready`: the video has played or followed the party here once; before that a seek is its
  // own start (where the viewer left off), not theirs.
  player = { s, fileId: s.fileId, ready: false, loadedAt: Date.now() };
  movingTo = party && hostHere() && party.file_id !== Number(s.fileId) ? Number(s.fileId) : null;
  const video = s.video;
  watchPlayer(video);
  // A new source (another quality or audio track) seeks to its place by itself, and catches up,
  // before it's ready again (keepInStep).
  for (const event of ["emptied", "loadstart"]) video.addEventListener(event, () => player?.s === s && Object.assign(player, { ready: false, loadedAt: Date.now() }));
  const events = ["play", "pause", "seeked"];
  events.forEach((e) => video.addEventListener(e, local));
  video.addEventListener("waiting", onWaiting);
  video.addEventListener("canplay", ready);
  video.addEventListener("playing", ready);
  const body = h("div", { class: "together" });
  const loop = setInterval(keepInStep, 1000);
  const draw = () => body.replaceChildren(...panelBody(ctx, panelTools).filter(Boolean));
  watchers.add(draw);
  watchers.add(sayOnPicture);
  draw();
  pickUp().then(() => {
    if (player?.s === s && onParty() && video.readyState < 3) stalled("load");
  });
  // Once the video can play: follow the party here, or, as its host, take it to this file.
  video.addEventListener(
    "canplay",
    async () => {
      await pickUp();
      if (player?.s === s) player.ready = true;
      if (!party || player?.s !== s) return;
      ready();
      if (onParty()) follow(party);
      else if (hostHere()) put({ file_id: Number(s.fileId), position_ms: 0, playing: !video.paused }, true);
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
      video.removeEventListener("waiting", onWaiting);
      video.removeEventListener("canplay", ready);
      video.removeEventListener("playing", ready);
      ready();
      clearInterval(loop);
      clearTimeout(startTimer);
      if (video.playbackRate !== 1) video.playbackRate = 1;
      watchers.delete(draw);
      watchers.delete(sayOnPicture);
      if (player?.s === s) (player = null), (movingTo = null);
    },
  };
}

// What the Together panel (party-panel.js) reads and does.
const panelTools = {
  party: () => party,
  me: () => me,
  onParty: () => onParty(),
  hostHere: () => hostHere(),
  here: () => here(),
  took: (answer) => took(answer),
  ended: (words) => ended(words),
  refresh: () => refresh(),
  timed: (ask) => timed(clock, ask),
};

// Joining with a code: the party's file opens and plays where the party is.
export function joinForm(ctx) {
  return joinFormWith(ctx, panelTools);
}
