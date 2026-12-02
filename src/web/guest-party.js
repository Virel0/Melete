// A watch party guest's page: someone with no account, in by an invite link
// (`#/guest/mpi_…`). They give a name, and the link's secret leaves the address bar at once.
// Then a small player follows the party (`/api/v1/party*`): it plays the file the party plays,
// where and as it plays, and sends their own play, pause and seek. They choose their own audio
// and subtitles. Loading or buffering, it says so, and the party waits for them a while (a load
// into a party under way only when it's slow).
//
// It chooses as the household's player does (player-choice.js): the file as it is when this
// browser plays it, its own audio is chosen and it's within the party's cap and the guest's
// own quality; the picture copied when only the container or the audio is the problem; else a
// conversion held to the cap.

import { SignedOut, announce, api, h, show } from "/web/lib.js";
import { HLS_MODULE, canFallBack, choose, conversionDecoders } from "/web/player-choice.js";
import { catchingUp, correct, expected, partyClock, partySeek, placeToSend, startsIn, timed, watchPlayer } from "/web/party-clock.js";
import { guestStage } from "/web/guest-player.js";
import { AUTO, autoQuality, fileRate } from "/web/auto-quality.js";
import { QUALITIES, keptQuality, qualityPick as pickQuality } from "/web/guest-quality.js";
import { LOWER_AFTER_WAIT_MS, MISMATCH_CHECKS, browsersOwn, followed, holdBudget, mismatch, ours, pageHidden, press, retrier, retryAfter, toSend, waitAfter } from "/web/party-intent.js";
import { blocked, sayBehind, sayChange, sayParty, sayStart, stateButton } from "/web/player-state.js";
import { DEAD_LINK, opening } from "/web/guest-invite.js";

const SEND_AFTER_MS = 300;
const SETTLE_MS = 800;

const g = {
  party: null,
  loop: null,
  startTimer: null,
  ticks: 0,
  quality: null,
  video: null,
  hls: null,
  source: null,
  file: null,
  audio: null,
  // How the file plays (player-choice.js), and whether HEVC or AV1 failed to play here.
  mode: null,
  onlyH264: false,
  following: 0,
  sendTimer: null,
  waitTimer: null,
  waitingSaid: false,
  // What the guest pressed, not sent yet, and the plays and pauses of the player's own making
  // (party-intent.js); sends under way; checks finding it unlike the party; whether the browser
  // wants a press to play; loading again after a drop; Auto's lowering on a wait; the subtitles.
  ...{ intent: null, made: [], sending: Promise.resolve(), inFlight: 0, mismatches: 0, blockedPlay: false },
  ...{ retry: null, lowerTimer: null, subtitle: null, reloading: false, holds: holdBudget() },
  note: null,
  side: null,
  // The player's stage, state card and menus (guest-player.js).
  ui: null,
};

const ENDED = "This watch party has ended, or your place in it has. Ask whoever invited you for a new link.";
// Why it ended for this guest, as the server says before the stream's last word.
const OVER = {
  ended: "This watch party has ended. Ask whoever invited you for a new link to the next one.",
  sent_away: "You were sent away from this watch party. Ask whoever invited you for a new link if that was a mistake.",
  left: "You left the watch party.",
};

// The guest's page: the join form for an invite in the address, or the party they're in.
export async function guestPage() {
  const invite = location.hash.match(/^#\/guest\/(mpi_[0-9a-f]+)$/)?.[1];
  if (invite) return openInvite(invite);
  try {
    enter(await timed(clock, () => api("/party")));
  } catch (err) {
    over(err instanceof SignedOut ? ENDED : `Couldn't open the watch party: ${err.message}`);
  }
}

// Asks about the invite before drawing anything: the form only for one that can let them in.
async function openInvite(invite) {
  let usable;
  try {
    ({ usable } = await api("/party/invite-check", { method: "POST", body: { invite } }));
  } catch (err) {
    show("", h("p", { class: "status", role: "alert" }, `Couldn't check the link: ${err.message}`));
    return;
  }
  let party = null;
  if (!usable) {
    try {
      party = await timed(clock, () => api("/party"));
    } catch {
      party = null;
    }
  }
  const next = opening(usable === true, party !== null);
  if (next === "join") return joinForm(invite);
  if (next === "party") {
    // The spent link leaves the address bar, as it does on joining.
    history.replaceState(null, "", "#/guest");
    return enter(party);
  }
  show("", h("p", { class: "status", role: "status" }, DEAD_LINK));
  document.title = DEAD_LINK;
}

function over(words) {
  stopAll();
  // The player's pause as it leaves the page isn't the guest's.
  g.party = null;
  show("Watch party", h("h1", {}, "Watch party"), h("p", { class: "status", role: "status" }, words));
}

// The name this browser gave last time, offered again: only the name, never any access, which
// ends with each party.
const NAME_KEY = "melete-guest-name";

function keptName() {
  try {
    return localStorage.getItem(NAME_KEY) ?? "";
  } catch {
    return "";
  }
}

function joinForm(invite) {
  const name = h("input", { id: "guest-name", autocomplete: "nickname", maxlength: "40", required: true, value: keptName() });
  const said = h("p", { class: "field-error", role: "alert" });
  const button = h("button", { type: "submit" }, "Join");
  const form = h(
    "form",
    { novalidate: true },
    h("div", { class: "field" }, h("label", { for: name.id }, "Your name"), h("p", { class: "note" }, "Shown to the others in the party."), name),
    said,
    h("div", { class: "form-actions" }, button),
  );
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!name.value.trim()) {
      said.textContent = "Type the name to show the others.";
      name.focus();
      return;
    }
    button.disabled = true;
    try {
      const joined = await timed(clock, () => api("/party/join", { method: "POST", body: { invite, name: name.value } }));
      try {
        localStorage.setItem(NAME_KEY, name.value.trim());
      } catch {
        // Blocked storage only means the name isn't offered next time.
      }
      // The link's secret is spent; it leaves the address bar and the history.
      history.replaceState(null, "", "#/guest");
      enter(joined);
    } catch (err) {
      said.textContent = err.message;
      button.disabled = false;
    }
  });
  show(
    "Join a watch party",
    h("h1", {}, "Join a watch party"),
    h("p", {}, "You've been invited to watch something together. Everyone in the party can play, pause and skip, and you choose your own audio and subtitles."),
    form,
  );
  name.focus();
}

// Where the party's file is now, in seconds.
// The server's clock as this browser sees it (party-clock.js).
const clock = partyClock();

function took(answer) {
  g.party = answer.party;
  draw();
}

// The party's page: what plays, who's waited for, the player, the choices, who's in it.
function enter(answer) {
  stopAll();
  g.video = h("video", { playsinline: true, preload: "auto", class: "guest-video" });
  g.note = h("p", { class: "status visually-hidden", role: "status" });
  g.ui = guestStage(g.video, answer.party.title, () => g.auto?.stalled());
  g.side = g.ui.bodies.together;
  // A seek stuck for good loads the video again (player-state.js).
  g.ui.card.onStuck = () => load();
  g.audio = null;
  g.file = null;
  g.quality = null;
  // The guest's quality: Auto fits their connection to the server (auto-quality.js).
  g.auto = autoQuality({
    video: g.video,
    chosen: keptQuality(AUTO_RUNGS),
    rungs: AUTO_RUNGS,
    fileBits: () => fileRate(g.file),
    url: async () => (await g.link()).stream_url,
    apply: (bits) => (g.quality = bits),
    reload: load,
    say: (text) => g.ui?.card.show("opening", { heading: "Lowering the quality", text }),
  });
  g.onlyH264 = false;
  watchPlayer(g.video);
  took(answer);
  for (const e of ["play", "pause", "seeked"]) g.video.addEventListener(e, () => local(e));
  g.video.addEventListener("waiting", () => g.reloading || stalled("stall"));
  g.video.addEventListener("canplay", ready);
  g.video.addEventListener("playing", ready);
  g.retry = retrier(() => g.video && load());
  g.video.addEventListener("playing", () => (g.retry.reset(), (g.reloading = false)));
  g.video.addEventListener("error", toH264);
  show("Watch party", g.ui.stage, g.note);
  g.loop = setInterval(keepInStep, 1000);
  load().then(async () => {
    listen();
    // A few samples to start from; the shortest round trip wins.
    for (let i = 0; i < 3; i++) await timed(clock, () => api("/party")).catch(() => {});
  });
}

// Plays the file the party plays: as it is, or a conversion; then where the party is.
async function load() {
  const p = g.party;
  // Another file (the first, or the next episode) is waited for; the guest's own reload of this
  // one (another quality or audio track) catches up instead, as a household member's does. Until
  // it plays, its stalls and the pause a new source makes aren't the guest's.
  const fresh = g.file?.id !== p?.file_id;
  g.reloading = true;
  try {
    g.file = await api("/party/file");
    const tracks = await api("/party/subtitles").catch(() => []);
    if (fresh) stalled("load");
    // One stream link for this file: measured for Auto, and played when it plays as it is.
    let link = null;
    g.link = () => (link ??= api("/party/play", { method: "POST" }));
    // The path only tells WebM from Matroska, which guests play converted alike.
    // HEVC or AV1 only where it gains, as for the household's player, under the party's cap.
    const [decoders] = await Promise.all([conversionDecoders(g.file), g.auto.start()]);
    const mode = choose({ ...g.file, path: "" }, { audio: g.audio, quality: g.quality, decoders, onlyH264: g.onlyH264, cap: p?.max_bitrate });
    g.mode = mode;
    let base;
    if (mode.direct) {
      base = (await g.link()).stream_url;
      unHls();
      g.video.src = base;
    } else {
      const { direct: _, ...ask } = mode;
      let made;
      try {
        made = await api("/party/transcode", { method: "POST", body: ask });
      } catch (err) {
        // The picture can't be copied after all (its keyframes, say): converted instead.
        if (err.status !== 422 || ask.video_codec !== "copy") throw err;
        made = await api("/party/transcode", { method: "POST", body: { ...ask, video_codec: "h264" } });
      }
      base = made.playlist_url.replace(/^\/api\/v1\/hls\/([^/]+)\/.*$/, "/api/v1/stream/$1");
      await playHls(made.playlist_url);
    }
    textTracks(base, tracks);
    g.ui?.showFile(g.file, base);
    draw();
    g.video.addEventListener("loadedmetadata", () => follow(g.party), { once: true });
    if (p !== g.party) follow(g.party);
  } catch (err) {
    if (err instanceof SignedOut) return over(ENDED);
    g.note.textContent = `Couldn't play it: ${err.message}`;
    g.ui?.card.show("failed", { heading: "This video can't play", text: err.message, actions: [stateButton("Try again", load, true)], tone: "fail" });
    // No answer at all (the connection dropped): tried again, sooner once it's back.
    if (err.status == null) g.retry?.soon();
  }
}

const unHls = () => ((g.hls?.destroy(), (g.hls = null)));

async function playHls(url) {
  unHls();
  if (g.video.canPlayType("application/vnd.apple.mpegurl")) {
    g.video.src = url;
    return;
  }
  const { default: Hls } = await import(HLS_MODULE);
  g.hls = new Hls({ enableWorker: false, startPosition: expected(g.party, clock) });
  g.hls.on(Hls.Events.ERROR, (_, data) => data.fatal && toH264());
  g.hls.on(Hls.Events.FRAG_LOADED, (_, data) => g.auto?.heard(data.frag?.stats));
  g.hls.loadSource(url);
  g.hls.attachMedia(g.video);
}

// An HEVC or AV1 conversion that fails to play: H.264 instead, once, as the household's player.
function toH264() {
  // Nothing to fall back to: a stream cut off (a dropped connection) is loaded again.
  if (!canFallBack(g.mode, g)) return g.retry?.soon();
  g.onlyH264 = true;
  g.mode = null;
  load();
}

function defaultAudio(file) {
  const audio = file.media?.audio ?? [];
  return (audio.find((a) => a.default) ?? audio[0])?.index ?? null;
}

// The file's text subtitles, from the guest's own stream link; none showing until chosen.
function textTracks(base, tracks) {
  for (const t of [...g.video.querySelectorAll("track")]) t.remove();
  for (const t of tracks.filter((t) => t.text)) {
    g.video.append(h("track", { kind: "subtitles", src: `${base}/subtitles/${t.track}.vtt`, label: trackLabel(t), srclang: /^[a-z]{2,3}$/.test(t.language ?? "") ? t.language : null }));
  }
  // The guest's choice holds over another quality or audio track.
  for (const t of g.video.textTracks) t.mode = t.label === g.subtitle ? "showing" : "disabled";
}

const trackLabel = (t) => [t.title, t.language, t.forced ? "forced" : null].filter(Boolean).join(" · ") || t.track;

// Plays the party where it plays.
function follow(p) {
  if (!g.video || !p) return;
  const video = g.video;
  const was = video.paused;
  g.following++;
  try {
    clearTimeout(g.startTimer);
    if (correct(video, p, clock) === "wait") {
      // A start set a moment ahead: played when it comes, with everyone.
      g.startTimer = setTimeout(() => g.party && follow(g.party), startsIn(p, clock));
    } else if (p.playing && video.paused) {
      video.play().catch((err) => {
        // Only the browser's refusal asks for a press; a play cut short by a new source isn't one.
        if (err?.name !== "NotAllowedError" || video !== g.video) return;
        g.blockedPlay = true;
        g.note.textContent = "Press play to join in.";
        blocked(g.ui?.card, video);
      });
    }
    if (!p.playing && !video.paused) video.pause();
  } finally {
    // The play or pause this makes is heard as the player's own, not the guest's.
    g.made = followed(g.made, was, video.paused, Date.now());
    setTimeout(() => g.following--, SETTLE_MS);
  }
}

// Each second while the party plays: the player kept to it, by speed (party-clock.js). Each
// minute, the clock asked afresh.
function keepInStep() {
  g.ticks++;
  if (!g.party || !g.video) return;
  // The countdowns on the picture move each second.
  sayChange(g.ui?.card, g.party, clock);
  sayParty(g.ui?.card, g.party, clock);
  sayStart(g.ui?.card, g.party, clock);
  // Each minute the clock asked afresh; a party that ended unseen (offline) is said.
  if (g.ticks % 60 === 0) timed(clock, () => api("/party")).catch((err) => err instanceof SignedOut && over(ENDED));
  // Playing while the party is paused, or paused while it plays, with nothing pressed waiting to
  // go: put as the party is, on the second check in a row that finds it so.
  const pending = Boolean(g.intent) || g.inFlight > 0 || g.following > 0;
  const kind = mismatch({ partyPlaying: g.party.playing, startsInMs: startsIn(g.party, clock), paused: g.video.paused, ended: g.video.ended, pending, blocked: g.blockedPlay, loading: g.video.readyState < 1, hidden: pageHidden() });
  g.mismatches = kind ? g.mismatches + 1 : 0;
  if (g.mismatches >= MISMATCH_CHECKS) return ((g.mismatches = 0), follow(g.party));
  if (!g.party.playing || g.video.paused || g.following) return;
  // A start still ahead: waited for as following does, so its pause isn't taken for this
  // guest's own and sent.
  if (startsIn(g.party, clock) > 0) return follow(g.party);
  correct(g.video, g.party, clock);
}

// What the guest pressed (party-intent.js), sent once presses close together are in, one send
// after another; nothing when the party already is as pressed, which the player then follows.
function send() {
  g.inFlight++;
  g.sending = g.sending.then(sendPressed).finally(() => g.inFlight--);
}
async function sendPressed() {
  const pressed = g.intent;
  g.intent = null;
  if (!g.party || !g.video) return;
  const body = toSend(pressed, g.party, g.party.playing ? placeToSend(g.video, g.party, clock, false) : g.party.position_ms);
  if (!body) return follow(g.party);
  try {
    took(await timed(clock, () => api("/party", { method: "PUT", body: { version: g.party.version, ...body } })));
    // The change as the server made it: a play starts with everyone, after the count.
    follow(g.party);
  } catch (err) {
    if (err instanceof SignedOut) return over(ENDED);
    if (err.status === 409) took(await timed(clock, () => api("/party")).catch(() => ({ party: g.party, server_time: clock.now() })));
    follow(g.party);
  }
}

// Play, pause or a seek here: kept as pressed and sent, unless it's the player's own (a seek of
// the party's, however long it takes, the player stepping over a gap, or a play or pause made
// following the party). Play while the party plays, with nothing else pressed (after a reload,
// say), catches up with it rather than sending this player's place.
function local(event) {
  // A player taken off the page (another invite opened in this tab, say) pauses as it goes.
  if (!g.party || !g.video?.isConnected) return;
  const kind = event === "seeked" ? "seek" : event;
  if (kind === "seek") {
    if (partySeek(g.video)) return;
  } else {
    const heard = ours(g.made, kind, Date.now());
    g.made = heard.list;
    if (heard.ours || browsersOwn(kind) || (kind === "pause" && g.reloading)) return;
  }
  if (kind === "play") g.blockedPlay = false;
  if (kind === "play" && g.party.playing && !g.intent) return follow(g.party);
  g.intent = press(g.intent, kind, { at: kind === "seek" ? Math.round(g.video.currentTime * 1000) : null, file: g.file?.id ?? null });
  clearTimeout(g.sendTimer);
  g.sendTimer = setTimeout(send, SEND_AFTER_MS);
}

async function sayWaiting(waiting) {
  if (!g.party || waiting === g.waitingSaid) return;
  g.waitingSaid = waiting;
  clearTimeout(g.lowerTimer);
  // Waited for a while: Auto lowers the guest's stream (party-intent.js says why).
  if (waiting) g.lowerTimer = setTimeout(() => g.waitingSaid && g.auto?.stalled(), LOWER_AFTER_WAIT_MS);
  try {
    took(await timed(clock, () => api("/party/waiting", { method: "PUT", body: { waiting } })));
  } catch (err) {
    if (err instanceof SignedOut) over(ENDED);
  }
}

// A stall or a load waits for this guest, unless it's catching up after its own seek; a load into
// a party under way only when slow (waitAfter), a stall only while not too often (holdBudget).
function stalled(reason) {
  if (!g.party || !(g.party.playing || g.party.held)) return;
  if (g.party.playing && catchingUp(g.video)) return;
  clearTimeout(g.waitTimer);
  g.waitTimer = setTimeout(() => (reason !== "stall" || g.waitingSaid || g.holds.wait(Date.now()) ? sayWaiting(true) : sayBehind(g.ui?.card)), waitAfter(reason, expected(g.party, clock)));
}

function ready() {
  clearTimeout(g.waitTimer);
  clearTimeout(g.lowerTimer);
  if (g.waitingSaid) sayWaiting(false);
}

// The party as it changes: a newer version followed, another file loaded, its end said.
function listen() {
  g.source?.close();
  g.source = new EventSource("/api/v1/party/events");
  let why = null;
  g.source.addEventListener("watch_party_over", (message) => {
    try {
      why = JSON.parse(message.data)?.reason ?? null;
    } catch {
      why = null;
    }
  });
  // Closed for good (the party gone, so the guest's access with it): said; otherwise opened again.
  const source = g.source;
  const reopen = () => setTimeout(() => g.source === source && listen(), retryAfter(g.retry?.tries() ?? 0));
  source.addEventListener("error", () => {
    if (source.readyState !== EventSource.CLOSED || g.source !== source) return;
    api("/party").then(reopen, (err) => (err instanceof SignedOut || err.status === 404 ? over(OVER[why] ?? ENDED) : reopen()));
  });
  g.source.addEventListener("watch_party", (message) => {
    let answer;
    try {
      answer = JSON.parse(message.data);
    } catch {
      return;
    }
    if (!answer) return over(OVER[why] ?? ENDED);
    const before = g.party;
    const newer = answer.party.version > before.version;
    if (answer.party.version >= before.version) took(answer);
    if (answer.party.file_id !== before.file_id) {
      g.ui?.stage.querySelector(".player-title").replaceChildren(g.party.title);
      g.audio = null;
      return load();
    }
    if (newer) follow(g.party);
  });
}

function stopAll() {
  clearInterval(g.loop);
  clearTimeout(g.startTimer);
  g.retry?.stop();
  clearTimeout(g.lowerTimer);
  g.intent = null;
  g.made = [];
  g.source?.close();
  g.source = null;
  unHls();
  clearTimeout(g.sendTimer);
  clearTimeout(g.waitTimer);
  g.waitingSaid = false;
  g.ui?.stop();
  g.ui = null;
}

// The guest's own quality (guest-quality.js): Auto's rungs, highest first.
const AUTO_RUNGS = QUALITIES.map(([bits]) => bits).filter((bits) => typeof bits === "number");
const qualityPick = () => pickQuality(g.auto?.chosen() ?? AUTO, (next) => g.auto.choose(next).then(load));

// Who's waited for (on the picture), and the menus: the guest's choices, who's in it, and Leave.
function draw() {
  if (!g.side || !g.party) return;
  const p = g.party;
  g.note.textContent = p.waiting?.length ? `Waiting for ${p.waiting.join(", ")}…` : "";
  sayChange(g.ui?.card, p, clock);
  sayParty(g.ui?.card, p, clock);
  sayStart(g.ui?.card, p, clock);
  const audio = g.file?.media?.audio ?? [];
  const pick = audio.length > 1 ? h("select", { id: "guest-audio" }, audio.map((a) => h("option", { value: String(a.index), selected: a.index === (g.audio ?? defaultAudio(g.file)) }, [a.title, a.language, a.channels ? `${a.channels} ch` : null].filter(Boolean).join(" · ") || `Track ${a.index}`))) : null;
  pick?.addEventListener("change", () => {
    g.audio = Number(pick.value);
    load();
  });
  const subs = [...(g.video?.textTracks ?? [])];
  const sub = subs.length ? h("select", { id: "guest-subtitles" }, h("option", { value: "" }, "Off"), subs.map((t, i) => h("option", { value: String(i), selected: t.mode === "showing" }, t.label))) : null;
  sub?.addEventListener("change", () => {
    g.subtitle = sub.value === "" ? null : (subs[Number(sub.value)]?.label ?? null);
    subs.forEach((t, i) => (t.mode = String(i) === sub.value ? "showing" : "disabled"));
  });
  const leave = h("button", { type: "button", class: "quiet" }, "Leave the party");
  leave.addEventListener("click", async () => {
    await api("/party/leave", { method: "POST" }).catch(() => {});
    over("You left the watch party.");
    announce("You left the watch party.");
  });
  // The household by first name (how many, from a server that doesn't send them), then the guests.
  const household = p.household_names?.length ? p.household_names : [`${p.household} from the household`];
  const people = [...household, ...p.guests.map((x) => (x.you ? `${x.name} (you)` : x.name))];
  const listen = [sub ? h("div", { class: "field" }, h("label", { for: sub.id }, "Subtitles"), sub) : null, pick ? h("div", { class: "field" }, h("label", { for: pick.id }, "Audio"), pick) : null];
  g.ui?.bodies.listen.replaceChildren(...(listen.some(Boolean) ? listen.filter(Boolean) : [h("p", { class: "note" }, "This video has no other audio or subtitles to choose.")]));
  g.ui?.bodies.settings.replaceChildren(
    ...[qualityPick(), p.max_bitrate ? h("p", { class: "note" }, `Your stream is held to ${Math.round(p.max_bitrate / 1_000_000)} Mbps by whoever started the party.`) : null].filter(Boolean),
  );
  g.side.replaceChildren(h("h3", {}, "In the party"), h("ul", { class: "party-people" }, people.map((name) => h("li", {}, name))), leave);
}
