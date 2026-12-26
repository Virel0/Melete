// Playing a file in the browser: the file as it is when the browser can play it, otherwise an
// HLS conversion from the server (only the container and audio changed when the video itself
// plays). Text subtitles come as WebVTT tracks; picture subtitles are drawn into a conversion.
// Progress goes back to the server every 10 seconds and on leaving.

import { SignedOut, announce, api, episodeLabel, h, loading, show } from "/web/lib.js";
import { HLS_MODULE, SOUNDS, audioLabel, chooseWithWhy, conversionDecoders, copyRefused, describe, fellBack, mse, probe, stuckOnCopy, subtitleLabel, transportFallback } from "/web/player-choice.js";
import { playerKeys, shortcutsHelp, stageFullscreen } from "/web/player-keys.js";
import { nextSubtitle, subtitleChips } from "/web/player-chips.js";
import { controlBar } from "/web/player-controls.js";
import { AUTO_RUNGS, chapterPicker, keptQuality, panelButtons, qualityPicker, speedPicker } from "/web/player-menus.js";
import { autoQuality, fileRate } from "/web/auto-quality.js";
import { episodeHref, episodeLinks, skipButtons, upNextPanel } from "/web/player-next.js";
import { offlinePanel } from "/web/player-offline.js";
import { canDrawAss, drawStyled, scaleStyled, serverDraws, stopStyled } from "/web/player-ass.js";
import { previewBar } from "/web/player-previews.js";
import { subtitleSearch } from "/web/player-subtitle-search.js";
import { playbackLog, reportButton } from "/web/player-report.js";
import { resumedNote, startAt } from "/web/player-resume.js";
import { attachParty } from "/web/watch-together.js";
import { sizePicker } from "/web/player-subtitle-size.js";
import { icon } from "/web/music-controls.js";
import { blocked, mediaFailure, stateButton, stateCard } from "/web/player-state.js";
import { startReports } from "/web/player-progress.js";
import { retrier } from "/web/party-intent.js";
import { playedAs } from "/web/file-choice.js";


// ---------- The page ----------

// `params`: movie=ID, or series=ID&season=S&episode=E, or series=ID alone for one of its
// extras; start=0 to play from the beginning.
export async function playerPage(fileId, params, ctx) {
  const movieId = params.get("movie");
  const seriesId = params.get("series");
  const seasonNumber = params.has("season") ? Number(params.get("season")) : null;
  const episodeNumber = Number(params.get("episode"));
  show("Play", loading("the video"));

  const { info, play, subtitles, title, season, extras } = await fetchPlaying(fileId, movieId, seriesId, seasonNumber, playedAs(params));
  // The recap, intro, credits and preview found in the episode, if any; each gets a Skip.
  const segments = play.segments;
  if (!ctx.current()) return;

  const episode = season?.episodes.find((e) => e.episode === episodeNumber);
  // A trailer or other extra keeps no progress, and is named after its title.
  const extra = extras?.find((e) => e.id === Number(fileId));
  const heading = extra ? `${title.title}: ${extra.title}` : (title?.title ?? info.path.split("/").pop());
  const seasonQuery = seasonNumber === null ? "" : `?season=${seasonNumber}`;
  const backHref = movieId ? `#/movies/${movieId}` : seriesId ? `#/series/${seriesId}${seasonQuery}` : "#/";
  // Starting over is said with each report, or the server keeps a saved position over one
  // near the start. Picking up starts a few seconds early when this browser asks.
  const restart = params.get("start") === "0";
  const start = startAt(play, restart);

  const textTracks = subtitles.filter((t) => t.text);
  // What the player's parts share: the video, the choices made, and the source playing.
  const s = {
    ctx,
    fileId,
    info,
    start,
    textTracks,
    streamBase: play.stream_url,
    video: videoWithTracks(play.stream_url, textTracks),
    status: h("p", { class: "status", role: "status" }),
    seriesId,
    subtitles,
    choice: { ...startingChoice(play.tracks, subtitles), sound: null, quality: keptQuality(), decoders: null, onlyH264: false },
    mode: null,
    hls: null,
    // Bumped by each load, so a slow answer for choices already changed again is dropped.
    loads: 0,
    keepsProgress: !extra,
    // The styled subtitles drawn over the video, if any, and the tracks that couldn't be.
    styled: null,
    plainOnly: new Set(),
    // The track the server drew into the picture of the conversion playing, if any.
    burned: null,
  };
  const video = s.video;
  s.log = playbackLog(video, Number(fileId));
  s.auto = autoQuality({ video, chosen: s.choice.quality, rungs: AUTO_RUNGS, fileBits: () => fileRate(info), url: () => s.streamBase, apply: (bits) => (s.choice.quality = bits), reload: () => load(s, video.currentTime).catch((err) => onError(s, err)), say: (text) => s.state.show("opening", { heading: "Lowering the quality", text }), log: s.log });
  convertWhenRefused(s);
  const subtitlesBox = subtitlePicker(s);
  const pickSubtitles = subtitlesBox?.querySelector("select") ?? null;
  const search = info.subtitle_search ? subtitleSearch(fileId, (track) => addTrack(s, subtitles, track)) : null;
  const party = attachParty(s, ctx);
  const panels = playerPanels(s, subtitlesBox, search, party);
  const seek = previewBar(video, fileId, play.stream_url, { trickplay: info.trickplay, chapters: info.chapters ?? [], credits: segments?.credits });
  const reports = startReports(s, restart);
  const where = { seriesId, seasonNumber, episodeNumber, season, episode, title };
  const episodes = episodeLinks(where);
  const upNext = upNextPanel(video, where, episodes, { ctx, report: reports.report, backHref, heading, credits: segments?.credits });
  // On the picture's top: Back, the title and the episode, and where it picked up.
  const top = h(
    "div",
    { class: "stage-top" },
    h("a", { class: "stage-back", href: backHref, "aria-label": `Back to ${title?.title ?? heading}`, title: "Back" }, icon("left")),
    h(
      "div",
      { class: "player-head" },
      h("h1", { class: "player-title" }, heading),
      episode ? h("p", { class: "player-episode" }, episodeLabel(seasonNumber, episodeNumber, episode.name)) : null,
      resumedNote(start, fileId, params),
    ),
  );
  const { stage, onKey, onFullscreen, controls } = framed(s, { segments, episodes, upNext, pickSubtitles, panels, seek, top });
  document.addEventListener("keydown", onKey);
  document.addEventListener("fullscreenchange", onFullscreen);

  ctx.onLeave(() => {
    reports.report(true);
    clearInterval(reports.timer);
    upNext.cancel();
    removeEventListener("pagehide", reports.onHide);
    document.removeEventListener("keydown", onKey);
    document.removeEventListener("fullscreenchange", onFullscreen);
    party.stop();
    s.again?.stop();
    detach(s);
    stopStyled(s);
    controls.stop();
    panels.stop();
    video.load();
  });

  // The picture fills the screen; finding subtitles and offline copies wait under it.
  const below = [search, info.offline ? offlinePanel(fileId, ctx) : null].filter(Boolean);
  show(episode ? `${heading}: ${episodeLabel(seasonNumber, episodeNumber)}` : heading, stage, below.length ? h("div", { class: "player-below" }, below) : null);
  await s.auto.start();
  s.choice.decoders = await conversionDecoders(info);
  await load(s, start);
}

// The stage, filling the screen: the picture, what floats over it (Back and the title at the
// top, Skip, the next episode, what the player has to say) and the controls, which go full
// screen together; and the keys, with C for the next subtitles and N for the next episode.
function framed(s, { segments, episodes, upNext, pickSubtitles, panels, seek, top }) {
  const over = h("div", { class: "stage-over" }, skipButtons(s.video, segments, s.fileId), upNext.card, upNext.panel, s.status);
  // A stall lowers Auto's quality, or offers Settings, where the quality is chosen.
  s.state = stateCard(s, { lowered: () => s.auto.stalled(), lowerQuality: () => (s.info.media?.video.length ? { label: "Choose a lower quality", choose: () => panels.open("settings") } : null), stuck: () => unstick(s) });
  // Loading again after the connection dropped (party-intent.js), afresh once it plays.
  s.again = retrier(() => s.ctx.current() && retry(s));
  s.video.addEventListener("playing", () => s.again.reset());
  const stage = h("div", { class: "stage player-stage" }, s.video, s.state.el, top, over);
  const { fullscreen, onFullscreen } = stageFullscreen(s.video, stage);
  const next = () => episodes.after.then((n) => (n ? (location.hash = episodeHref(s.seriesId, n)) : announce("There's no next episode.")));
  const controls = controlBar(s.video, stage, { seek, panels, fullscreen });
  controls.offerNext(episodes.after.then((n) => (n ? next : null)));
  s.controls = controls;
  stage.append(controls.el);
  const onKey = playerKeys(s.video, {
    subtitles: () => nextSubtitle(pickSubtitles),
    next,
    fullscreen,
  });
  return { stage, onKey, onFullscreen, controls };
}

// The control bar's panels: Subtitles and audio (every subtitle choice as a chip, their size,
// finding more, then the audio track and the sound), Settings (speed, quality, chapters, the
// keyboard's shortcuts) and Watch together, each only when it has something.
function playerPanels(s, subtitlesBox, search, party) {
  if (subtitlesBox) subtitlesBox.hidden = true;
  const find = search
    ? h("button", { type: "button", class: "quiet", onclick: () => (panels.close(), search.scrollIntoView({ block: "center" }), search.querySelector("select, input, button")?.focus()) }, "Find more subtitles")
    : null;
  const size = subtitlesBox ? sizePicker(s.video, (scale) => scaleStyled(s, scale)) : null;
  const subtitleBody = [subtitleChips(subtitlesBox?.querySelector("select"), s.video, Infinity), subtitlesBox, size, find].filter(Boolean);
  const audioBody = [audioPicker(s), soundPicker(s)].filter(Boolean);
  const requality = (bits) => s.auto.choose(bits).then(() => load(s, s.video.currentTime)).catch((err) => onError(s, err));
  const quality = s.info.media?.video.length ? qualityPicker(s.choice.quality, requality) : null;
  const settingsBody = [speedPicker(s.video, party), quality, chapterPicker(s.video, s.info.chapters ?? []), reportButton(s.log, s.ctx), shortcutsHelp()].filter(Boolean);
  const listenBody = [...subtitleBody, ...audioBody];
  const panels = panelButtons(
    [
      listenBody.length ? { name: "subtitles", label: "Subtitles and audio", short: "Subtitles", body: listenBody } : null,
      { name: "settings", label: "Settings", body: settingsBody },
      { name: "together", label: "Watch together", short: "Together", body: [party.body] },
    ].filter(Boolean),
    () => s.controls?.wake(),
  );
  return panels;
}

// The file, how to play it, its subtitles, and the movie or series and season it belongs to.
// Playing it says what it's played as (`asked`), so the server refuses a file that isn't that
// title's or episode's any more.
async function fetchPlaying(fileId, movieId, seriesId, seasonNumber, asked) {
  const subtitlesOrNone = api(`/files/${fileId}/subtitles`).catch((err) => {
    if (err instanceof SignedOut) throw err;
    return [];
  });
  const owner = movieId ? `/movies/${movieId}` : seriesId ? `/series/${seriesId}` : null;
  const [info, play, subtitles, title, season, extras] = await Promise.all([
    api(`/files/${fileId}`),
    api(`/files/${fileId}/play${asked}`, { method: "POST" }),
    subtitlesOrNone,
    movieId ? api(`/movies/${movieId}`) : seriesId ? api(`/series/${seriesId}`) : null,
    seriesId && seasonNumber !== null ? api(`/series/${seriesId}/seasons/${seasonNumber}`) : null,
    // To tell an extra by its id; an episode's link (with its season) is never one.
    owner && seasonNumber === null ? api(`${owner}/extras`) : null,
  ]);
  return { info, play, subtitles, title, season, extras };
}

// The video element, with the text subtitles as WebVTT tracks.
function videoWithTracks(streamBase, textTracks) {
  // Full screen is the stage's (the page's button, F and a double-click), so Skip and the next
  // episode come too.
  // Melete's own controls (`player-controls.js`) stand in for the browser's. Its full screen stays
  // off for a browser that shows its own anyway: full screen is the stage's.
  const video = h("video", { playsinline: true, preload: "metadata", controlslist: "nofullscreen" });
  for (const t of textTracks) {
    video.append(
      h("track", {
        kind: "subtitles",
        src: `${streamBase}/subtitles/${t.track}.vtt`,
        label: subtitleLabel(t),
        srclang: t.language && /^[a-z]{2,3}$/.test(t.language) ? t.language : null,
      }),
    );
  }
  return video;
}

// ---------- Sources ----------

// Stops a conversion's hls.js, if any, and takes the video's source away.
function detach(s) {
  s.hls?.destroy();
  s.hls = null;
  s.video.removeAttribute("src");
}

// Plays a conversion's playlist: through hls.js where the browser has Media Source, otherwise
// the browser's own HLS.
async function attachHls(s, url, at, mine) {
  if (mse) {
    const { default: Hls } = await import(HLS_MODULE);
    if (!s.ctx.current() || mine !== s.loads) return;
    if (Hls.isSupported()) {
      s.hls = new Hls({ enableWorker: false, startPosition: at });
      s.hls.on(Hls.Events.ERROR, (_, data) => {
        if (!s.ctx.current() || mine !== s.loads) return;
        s.log.note("conversion_error", { type: data.type, details: data.details, fatal: data.fatal, status: data.response?.code ?? null });
        if (copyRefused(data)) s.refused = mine;
        if (data.fatal && copyRefused(data) && transportFallback(s)) return resume(s, at);
        if (data.fatal && !toH264(s, data.details)) failed(s, "The converted video stopped loading. Try again, or pick other settings.");
      });
      s.hls.on(Hls.Events.FRAG_LOADED, (_, data) => {
        if (!s.ctx.current() || mine !== s.loads) return;
        s.refused = null;
        s.auto.heard(data.frag?.stats);
      });
      s.hls.loadSource(url);
      s.hls.attachMedia(s.video);
      return;
    }
  }
  if (probe.canPlayType("application/vnd.apple.mpegurl")) {
    s.video.src = url;
    seekWhenReady(s.video, at);
    return;
  }
  throw new Error("This browser can't play converted video. Try a current Firefox, Chrome or Safari.");
}

// Moves to `at` seconds once the video knows its length.
function seekWhenReady(video, at) {
  if (at > 0) video.addEventListener("loadedmetadata", () => (video.currentTime = at), { once: true });
}

// Puts the source the current choices call for in place, keeping the position.
async function load(s, at, play = true) {
  const { mode: next, why } = chooseWithWhy(s.info, s.choice);
  if (s.mode && JSON.stringify(next) === JSON.stringify(s.mode)) return;
  s.mode = next;
  s.log.note("mode", { mode: next });
  if (why) s.log.note("codec", { video_codec: next.video_codec, why });
  s.burned = null;
  const mine = ++s.loads;
  s.status.textContent = s.mode.direct ? "Starting…" : "Asking the server to convert the video…";
  if (!s.mode.direct && play) s.state?.show("opening", { heading: "Getting the video ready", text: "The server is converting it for this browser. It starts in a moment." });
  detach(s);
  if (s.mode.direct) {
    s.video.src = s.streamBase;
    seekWhenReady(s.video, at);
  } else {
    const { direct: _, ...request } = s.mode;
    let answer;
    try {
      answer = await api(`/files/${s.fileId}/transcode`, { method: "POST", body: request });
    } catch (err) {
      if (!s.ctx.current() || mine !== s.loads) return;
      if (err.status === 422 && transportFallback(s)) return load(s, at, play);
      throw err;
    }
    if (!s.ctx.current() || mine !== s.loads) return;
    // A track the server drew into the picture isn't also shown on top.
    s.burned = answer.burned_subtitle ?? null;
    await attachHls(s, answer.playlist_url, at, mine);
    if (!s.ctx.current() || mine !== s.loads) return;
  }
  s.status.textContent = describe(s.mode);
  showTracks(s);
  // The click that opened the player lets it start with sound; if the browser still says no,
  // the picture asks for a press of Play.
  if (play) s.video.play().catch((err) => err?.name === "NotAllowedError" && blocked(s.state, s.video));
}

// Says what went wrong, on the picture and in the status, with a button to try again.
function failed(s, message) {
  s.status.textContent = "";
  s.status.append(h("span", { class: "error" }, message), " ", h("button", { type: "button", class: "quiet", onclick: () => retry(s) }, "Try again"));
  s.state?.show("failed", { heading: "This video can't play", text: message, actions: [stateButton("Try again", () => retry(s), true)], tone: "fail" });
}

// Loads the source again from where the video was.
function retry(s) {
  const at = s.video.currentTime || s.start;
  s.mode = null;
  load(s, at).catch((err) => onError(s, err));
}

const unstick = (s) => (stuckOnCopy(s) ? resume(s, s.start) : retry(s));

// Loads other choices from where the video is (`at` when it hasn't got anywhere), still paused if it was.
const resume = (s, at) => load(s, s.video.readyState > 0 || s.video.currentTime > 0 ? s.video.currentTime : at, !s.video.paused).catch((err) => onError(s, err));

// A load that failed: back to sign-in when signed out, otherwise said under the video.
function onError(s, err) {
  if (err instanceof SignedOut) return s.ctx.signedOut();
  failed(s, err.message);
  // No answer at all (the connection dropped): tried again, sooner once it's back.
  if (err.status == null) s.again?.soon();
}

// An HEVC or AV1 conversion that fails to play: H.264 instead, once (player-choice.js).
const toH264 = (s, error) => fellBack(s, error, () => load(s, s.video.currentTime || s.start).catch((err) => onError(s, err)));

// When the browser can't play the file as it is, after all, the player asks for a conversion.
const MEDIA_ERR_NETWORK = 2;
function convertWhenRefused(s) {
  s.video.addEventListener("error", () => {
    if (!s.mode || !s.ctx.current()) return;
    // The stream cut off by the network: loaded again once it's back, not converted.
    if (s.video.error?.code === MEDIA_ERR_NETWORK) return (failed(s, mediaFailure(s.video)), s.again?.soon());
    // The browser turned the file down after all: convert it instead, once.
    if (s.mode.direct && !s.choice.fallback) {
      s.choice.fallback = true;
      load(s, s.video.currentTime || s.start).catch((err) => onError(s, err));
      return;
    }
    if (toH264(s, `media error ${s.video.error?.code ?? "unknown"}`)) return;
    if (!s.hls) failed(s, mediaFailure(s.video));
  });
}

// ---------- Audio and subtitles ----------

// The tracks to start with: those the server picked for this user (their languages, or what
// they chose earlier in the series), else the default audio with forced subtitles (signs,
// foreign dialogue) on.
function startingChoice(picked, subtitles) {
  const track = picked ? subtitles.find((t) => t.track === picked.subtitle) : subtitles.find((t) => t.forced && t.text);
  return {
    audio: picked?.audio ?? null,
    subtitle: track?.track ?? null,
    burn: track && !track.text ? track.track : null,
    serverDraws: serverDraws(track),
    fallback: false,
  };
}

// Tells the server what was chosen by hand in an episode, so the series' next ones start so.
function rememberChoice(s) {
  if (!s.seriesId) return;
  const audio = (s.info.media?.audio ?? []).find((a) => a.index === s.choice.audio);
  const subtitle = s.subtitles.find((t) => t.track === s.choice.subtitle);
  const body = {
    audio_language: audio?.language ?? null,
    subtitle: subtitle ? { language: subtitle.language ?? null, forced: subtitle.forced, hearing_impaired: subtitle.hearing_impaired } : null,
  };
  // Playing goes on whether or not it's kept.
  api(`/files/${s.fileId}/track-choice`, { method: "PUT", body }).catch(() => {});
}

// The audio track picker, when the file has more than one.
function audioPicker(s) {
  const audioStreams = s.info.media?.audio ?? [];
  if (audioStreams.length <= 1) return null;
  const defaultAudio = audioStreams.find((a) => a.default) ?? audioStreams[0];
  const starting = audioStreams.find((a) => a.index === s.choice.audio) ?? defaultAudio;
  const select = h(
    "select",
    { id: "audio-track" },
    audioStreams.map((a) => h("option", { value: a.index, selected: a === starting }, audioLabel(a))),
  );
  select.addEventListener("change", () => {
    s.choice.audio = Number(select.value);
    rememberChoice(s);
    load(s, s.video.currentTime).catch((err) => onError(s, err));
    announce(`Audio: ${select.selectedOptions[0].textContent}`);
  });
  return h("div", {}, h("label", { for: "audio-track" }, "Audio"), select);
}

// How the sound is made, when the file has any: as mixed, or converted by the server for clearer
// dialogue or an even volume.
function soundPicker(s) {
  if (!s.info.media?.audio.length) return null;
  const select = h(
    "select",
    { id: "sound-mode" },
    SOUNDS.map((sound) => h("option", { value: sound.mode }, sound.label)),
  );
  select.addEventListener("change", () => {
    s.choice.sound = select.value || null;
    load(s, s.video.currentTime).catch((err) => onError(s, err));
    announce(`Sound: ${select.selectedOptions[0].textContent}`);
  });
  return h("div", {}, h("label", { for: "sound-mode" }, "Sound"), select);
}

// The subtitle picker, kept in step with the video's own captions menu; shown when there are
// subtitles.
function subtitlePicker(s) {
  const subtitles = s.subtitles;
  const subtitleSelect = h(
    "select",
    { id: "subtitle-track" },
    h("option", { value: "" }, "Off"),
    subtitles.map((t) => h("option", { value: t.track }, subtitleLabel(t))),
  );
  subtitleSelect.value = s.choice.subtitle ?? "";
  subtitleSelect.addEventListener("change", () => {
    const picked = subtitles.find((t) => t.track === subtitleSelect.value) ?? null;
    s.choice.subtitle = picked?.track ?? null;
    s.choice.burn = picked && !picked.text ? picked.track : null;
    s.choice.serverDraws = serverDraws(picked);
    rememberChoice(s);
    showTracks(s);
    load(s, s.video.currentTime).catch((err) => onError(s, err));
  });
  // The player's own captions menu changes tracks too; keep the list in step. Showing the
  // chosen track fires this as well, which changes nothing and so isn't remembered.
  s.video.textTracks.addEventListener("change", () => {
    if (drawnIn(s)) return;
    const i = [...s.video.textTracks].findIndex((track) => track.mode === "showing");
    // None showing while styled subtitles are drawn over the video is how they're shown.
    if (i < 0 && s.styled) return;
    const shown = i >= 0 ? s.textTracks[i].track : null;
    if (shown === s.choice.subtitle) return;
    s.choice.subtitle = shown;
    subtitleSelect.value = s.choice.subtitle ?? "";
    rememberChoice(s);
    showTracks(s);
  });
  const shown = subtitles.length || s.info.subtitle_search;
  return shown ? h("div", {}, h("label", { for: "subtitle-track" }, "Subtitles"), subtitleSelect) : null;
}

// A text track fetched while playing: added to the video and the subtitle list, and shown.
function addTrack(s, subtitles, track) {
  if (!subtitles.some((t) => t.track === track.track)) {
    subtitles.push(track);
    s.textTracks.push(track);
    s.video.append(h("track", { kind: "subtitles", src: `${s.streamBase}/subtitles/${track.track}.vtt`, label: subtitleLabel(track) }));
    document.getElementById("subtitle-track")?.append(h("option", { value: track.track }, subtitleLabel(track)));
  }
  s.choice.subtitle = track.track;
  s.choice.burn = null;
  s.choice.serverDraws = null;
  const select = document.getElementById("subtitle-track");
  if (select) select.value = track.track;
  showTracks(s);
}

// Whether the chosen subtitles are drawn into the picture: a picture track, or a track the
// server drew in.
function drawnIn(s) {
  return Boolean(s.choice.burn || (s.burned && s.burned === s.choice.subtitle));
}

// Shows the chosen text track, and none when a picture subtitle is drawn into the video. A
// styled ASS/SSA track is drawn as it was made, over the video, where the browser can; else, or
// when that fails, its WebVTT version shows.
function showTracks(s) {
  const chosen = drawnIn(s) ? null : s.textTracks.find((t) => t.track === s.choice.subtitle);
  const styled = chosen?.ass && !s.plainOnly.has(chosen.track) && canDrawAss() ? chosen : null;
  drawStyled(s, styled, (track) => {
    s.plainOnly.add(track.track);
    announce("These subtitles can't be drawn with their styles here; showing them plain.");
    showTracks(s);
  });
  const shownIndex = drawnIn(s) || styled ? -1 : s.textTracks.findIndex((t) => t.track === s.choice.subtitle);
  [...s.video.textTracks].forEach((track, i) => (track.mode = i === shownIndex ? "showing" : "disabled"));
}
