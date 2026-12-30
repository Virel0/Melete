import { HLS_MODULE, mse } from "/web/player-choice.js";
import { announce, clock, h } from "/web/lib.js";
import { previewPace, refillPlan, secondsAhead, watchReadiness } from "/web/preview-readiness.js";
import { checkPreview } from "/web/preview-index.js";

// Missing pieces and transport failures need different advice. Only the
// server can confirm a backup passed verification. Lose the advice rather
// than reconnecting or interrupting a working video.
export function watchPieces(video, path, signal, current) {
  const label = h("span", { role: "status", class: "note", hidden: true });
  let source, timer;
  function clear() {
    clearTimeout(timer);
    label.textContent = "";
    label.hidden = true;
  }
  function stop() {
    source?.close();
    source = null;
    clear();
  }
  function start() {
    if (!current()) return;
    try { source = new EventSource(`/api/v1${path}/health`); }
    catch { return; }
    source.onerror = stop;
    source.onmessage = event => {
      if (!source || !current()) return;
      const text = event.data === "waiting" ? "Waiting for a verified piece."
        : event.data === "recovered" ? "A backup supplied a verified piece." : "";
      if (!text) return;
      if (label.textContent !== text) label.textContent = text;
      label.hidden = false;
      clearTimeout(timer);
      timer = setTimeout(clear, 12000);
    };
  }
  video.addEventListener("play", start, { once: true, signal });
  video.addEventListener("seeking", clear, { signal });
  video.addEventListener("ended", stop, { signal });
  signal.addEventListener("abort", stop, { once: true });
  return label;
}

// No progress reports or persisted position. The browser owns the media
// buffer. Reopen its current source only after a failure or a prolonged stall.
export function previewBuffer(ctx, video, path, signal, revoke, downloading, mime, stream) {
  const ahead = h("span", { class: "note" });
  const notice = h("span", { role: "status" });
  const stop = h("button", { type: "button", class: "quiet", hidden: true }, "Stop retries");
  const retry = h("button", { type: "button", class: "quiet", hidden: true }, "Retry playback");
  const stay = h("button", { type: "button", class: "quiet", hidden: true }, "Stay paused");
  const panel = h("div", { class: "form-actions", hidden: true }, ahead, notice, stay, stop, retry);
  const plan = refillPlan();
  let refill;
  const delays = [2, 4, 8, 16, 30, 45];
  let played = false, expedited = false, reconnect;
  let wanted = false, attempts = 0, position = 0, restore = false, since = null;
  let deferred = 0, progressed = false;
  function clearAttempts() {
    attempts = deferred = 0;
    expedited = progressed = false;
  }
  let timer, checking, scheduled = false, generation = 0;
  const current = () => !signal.aborted && ctx.current();
  const on = (event, fn) => video.addEventListener(event, fn, { signal });
  function show(text = "") {
    notice.textContent = text;
    panel.hidden = !text && !ahead.textContent;
  }
  function release() {
    if (!refill) return;
    clearTimeout(refill.timer);
    video.preload = refill.preload;
    refill = null;
    stay.hidden = true;
  }
  function resume() {
    const load = ++generation;
    video.play().catch(error => {
      if (!current() || load !== generation || error.name === "AbortError" || video.error) return;
      halt("Playback needs a click to resume.");
    });
    waiting();
  }
  function finishRefill() {
    if (!refill || !current() || !wanted || video.error || video.ended || video.seeking) return;
    release();
    show("Buffering…");
    if (video.paused) resume();
  }
  function refillTimeout() {
    if (!refill) return;
    const delay = refill.growth?.delay() ?? 0;
    if (delay > 0) refill.timer = setTimeout(refillTimeout, delay);
    else finishRefill();
  }
  function remaining() {
    return Number.isFinite(video.duration) ? Math.max(0, video.duration - video.currentTime) : Infinity;
  }
  function setTarget() {
    // Convert seconds at the viewer's speed to media seconds. Even at
    // high speed, keep the same upper limit and original refill deadline.
    refill.target = Math.min(9, Math.ceil(refill.seconds * video.playbackRate));
    show(`Refilling to ${Math.min(refill.target, Math.ceil(remaining()))} s before resuming…`);
  }
  on("ratechange", () => {
    plan.clear();
    if (!refill) return;
    if (!Number.isFinite(video.playbackRate) || video.playbackRate <= 0) return paused();
    setTarget();
    meter();
  });
  function starved() {
    waiting();
    if (!current() || !wanted || scheduled || restore || video.paused || video.seeking ||
        video.ended || video.error || video.readyState >= 3 || secondsAhead(video) >= 1) return;
    if (!Number.isFinite(video.playbackRate) || video.playbackRate <= 0) return;
    const { seconds, growth } = plan.target(secondsAhead(video));
    since = null;
    if (!seconds || remaining() <= 1) return;
    // Only hold a player that has actually run out. Keep the original stall
    // deadline and release even if the browser suspends loading while paused.
    refill = {
      seconds, growth, ownPause: true, preload: video.preload, timer: setTimeout(refillTimeout, 6000),
    };
    stay.hidden = false;
    setTarget();
    video.preload = "auto";
    video.pause();
  }
  function meter() {
    const seconds = video.readyState && !video.ended ? secondsAhead(video) : null;
    const text = seconds == null ? "" : `Buffered ahead · ${Math.floor(seconds)} s`;
    if (ahead.textContent !== text) ahead.textContent = text;
    panel.hidden = !text && !notice.textContent;
    if (refill && seconds != null && (seconds >= Math.min(refill.target, remaining()) ||
        refill.growth?.recovered(seconds, video.playbackRate))) finishRefill();
    return seconds;
  }
  function cancel() {
    release();
    if (timer != null) clearTimeout(timer);
    timer = reconnect = null;
    checking?.abort();
    checking = null;
    stop.hidden = true;
    scheduled = false;
  }
  function reset() {
    generation++;
    cancel();
    plan.clear();
    wanted = restore = played = false;
    position = 0;
    clearAttempts();
    since = null;
    retry.hidden = true;
    ahead.textContent = "";
    readiness.clear();
    show();
  }
  function halt(message) {
    generation++;
    cancel();
    plan.clear();
    wanted = false;
    video.pause();
    retry.hidden = false;
    show(message);
  }
  function reload() {
    cancel();
    plan.clear();
    wanted = false;
    restore = true;
    retry.hidden = true;
    since = null;
    ahead.textContent = "";
    // Loading again goes back to the default speed.
    const speed = video.playbackRate;
    video.load();
    video.playbackRate = speed;
    wanted = true;
    resume();
  }
  // Only inspect an active MP4 before metadata arrives. Once a likely
  // index is pending, keep the same URL and check just that range.
  async function check(firstByte, tail) {
    if (!current() || !wanted) return;
    attempts++;
    show(`Checking video at ${clock(position)}…`);
    const job = checking = new AbortController();
    const timeout = setTimeout(() => job.abort(), 15000);
    job.signal.addEventListener("abort", () => clearTimeout(timeout), { once: true });
    const inspect = downloading && mime === "video/mp4" && !played && !position &&
      !video.readyState && !video.seeking && (attempts === 1 || firstByte);
    let result = { status: 0, tail };
    try {
      // Reserve the later attempts for ordinary reopens. A seek or an
      // unfinished restore cannot use a gap from the previous position.
      const gap = stream && played && since != null && !video.seeking && !restore && attempts <= 2;
      result = await checkPreview(path, job.signal, firstByte, inspect, tail, gap);
    } catch { /* A timeout or offline connection costs one attempt. */ }
    finally { clearTimeout(timeout); }
    if (checking !== job || !current() || !wanted) return;
    checking = null;
    scheduled = false;
    const { status, minimum } = result;
    if (result.deferred) deferred++;
    if ([401, 403, 404, 409, 410].includes(status)) return revoke(status);
    if (status === 200 || status === 206) return reload();
    if (status && ![408, 429, 502, 503, 504].includes(status)) return halt("This preview is unavailable.");
    schedule(firstByte, minimum, !status, result.tail);
  }
  function schedule(firstByte = false, minimum = 0, disconnected = false, tail) {
    if (!current() || !wanted || scheduled) return;
    cancel();
    // A failed startup might be an unsupported format. Only extend the
    // retry window after progress or an explicit pending MP4 range.
    // A confirmed gap consumed a check without reopening. Only a player
    // that made progress after a reload can use those missed attempts.
    const limit = played || tail ? delays.length + (progressed ? deferred : 0) : 3;
    if (attempts >= limit || minimum > 60) return halt("Playback is still waiting for data. Try again later.");
    const delay = Math.max(delays[attempts] ?? delays.at(-1), minimum);
    scheduled = true;
    stop.hidden = false;
    const reason = disconnected ? "No reply from the server"
      : tail ? "Waiting for MP4 metadata" : "Waiting for video";
    show(`${reason} at ${clock(position)}. Retry ${attempts + 1} of ${limit} in ${delay} s.`);
    const run = () => {
      if (timer !== id) return;
      clearTimeout(id);
      timer = reconnect = null;
      check(firstByte, tail);
    };
    const id = timer = setTimeout(run, delay * 1000);
    // A browser's online event says nothing about the server. It can
    // advance one long wait after a transport failure, never a server
    // backoff, and still costs a normal authenticated check.
    if (disconnected && played && attempts >= 3 && !expedited) {
      reconnect = () => { expedited = true; run(); };
    }
  }
  globalThis.addEventListener?.("online", () => reconnect?.(), { signal });
  let lastProgress = -Infinity;
  function waiting() {
    if (!wanted || scheduled || timer != null || !current()) return;
    stop.hidden = attempts === 0;
    show(video.seeking ? `Buffering at ${clock(position)}…` : "Buffering…");
    // Reloading before a large MP4 header arrives discards all of its bytes.
    // Only extend the initial wait while the browser still reports data.
    const deadline = performance.now() + 96000;
    function expired() {
      const now = performance.now();
      if (!played && !position && !video.seeking && !video.readyState &&
          now < deadline && now - lastProgress < 4000) timer = setTimeout(expired, 4000);
      else schedule();
    }
    timer = setTimeout(expired, 32000);
  }
  function moving() {
    if (!wanted || video.paused || video.seeking || video.error || restore) return;
    if (timer != null || notice.textContent) {
      cancel();
      show();
    }
    since ??= video.currentTime;
    // A reload can emit 'playing' and fail again immediately. That must
    // not renew the budget. Require sustained forward playback.
    if (deferred && video.currentTime - since >= 1) progressed = true;
    if (video.currentTime - since >= 10) clearAttempts();
  }
  on("play", () => {
    if (video.paused && !video.error) return;
    if (refill) {
      release();
      show("Buffering…");
    }
    wanted = true;
    retry.hidden = true;
    waiting();
  });
  on("playing", moving);
  on("progress", () => { lastProgress = performance.now(); meter(); });
  on("canplay", meter);
  on("waiting", starved);
  on("stalled", () => { if (video.readyState < 3) waiting(); });
  on("timeupdate", () => {
    const seconds = meter();
    if (restore || video.error || video.seeking) return;
    if (wanted && !video.paused && video.currentTime > position && video.readyState >= 3) {
      played = true;
      moving();
      plan.observe(video.currentTime, seconds, video.currentTime - since, video.playbackRate);
    }
    position = video.currentTime;
  });
  on("seeking", () => {
    if (restore) return;
    // Restoring a playhead also fires seeking. Discard the allowance
    // when the viewer has moved away from the saved position.
    if (Math.abs(video.currentTime - position) > 0.25) {
      deferred = 0;
      progressed = false;
    }
    // Only the refill paused the video: the viewer still wants it playing.
    const held = Boolean(refill);
    cancel();
    plan.clear();
    show();
    since = null;
    position = video.currentTime;
    meter();
    if (held) resume();
    else waiting();
  });
  on("seeked", meter);
  on("loadedmetadata", () => {
    if (restore) {
      restore = false;
      if (position > 0) video.currentTime = position;
    }
    meter();
  });
  function paused() {
    generation++;
    wanted = false;
    since = null;
    readiness.clear();
    cancel();
    plan.clear();
    show();
  }
  on("pause", () => {
    if (refill?.ownPause) {
      refill.ownPause = false;
      return;
    }
    // A failed media request may pause the element before firing 'error'.
    if (video.paused && !video.error && wanted) paused();
  });
  stay.addEventListener("click", () => {
    if (refill) paused();
  }, { signal });
  on("ended", reset);
  on("error", () => {
    if (!video.error) return;
    if (!wanted) {
      // A paused seek can fail too. Offer a retry without starting playback.
      if (retry.hidden) halt("This preview could not load. Retry when the video is available.");
      return;
    }
    // A connection can drop between timeupdate events. Use the final
    // playhead reading without replacing a seek or a pending restore.
    if (video.error.code === 2 && played && !restore && !video.seeking &&
        Number.isFinite(video.currentTime) && video.currentTime > position) {
      position = video.currentTime;
    }
    // A failed reopen can surface as "source unsupported" before the
    // new metadata arrives, even for a source that was already playing.
    if (video.error.code === 2 || (video.error.code === 4 && restore && played)) return schedule();
    if (video.error.code === 4 && !position && attempts === 0) return schedule(true);
    // Deluge may have the first byte but still lack a later opening piece.
    // Recheck access with HEAD within the same startup budget.
    if (video.error.code === 4 && downloading && restore && !played && !position) return schedule();
    halt("The browser could not play this video. Check the format or try again later.");
  });
  stop.addEventListener("click", () => halt("Automatic retries stopped."), { signal });
  retry.addEventListener("click", () => {
    if (!current()) return;
    clearAttempts();
    reload();
  }, { signal });
  signal.addEventListener("abort", reset, { once: true });
  const readiness = watchReadiness(video, signal, current, () => wanted);
  return { panel, readiness: readiness.row, observeDownload: readiness.observeDownload };
}

// The server controls the ceiling. Start each preview at the lowest cost.
export function conversionQuality(result, files) {
  const limit = result.hls_max_height;
  if (result.hls !== true || ![720, 1080].includes(limit) || !files.some(file => file.mime === "video/mp4")) {
    return { suffix: () => "" };
  }
  const heights = [360, 720, 1080].filter(value => value <= limit);
  const select = h("select", {}, ...heights.map(value => h("option", { value }, `Up to ${value}p`)));
  // Native HLS controls its own requests. Offer Auto only where we can
  // measure each conversion and choose the next cut through hls.js.
  const canAdapt = mse?.isTypeSupported?.('video/mp4; codecs="avc1.42E01E,mp4a.40.2"');
  if (canAdapt) select.append(h("option", { value: "auto" }, `Auto (up to ${limit}p)`));
  const control = h("label", {}, "H.264 conversion quality ", select);
  return {
    control,
    autoHeight: () => canAdapt && select.value === "auto" ? limit : undefined,
    suffix() {
      const height = Number(select.value);
      return height !== 360 && heights.includes(height) ? `&height=${height}` : "";
    },
  };
}

// Keep the playlist at 360p. Each cut starts independently and is marked
// as a discontinuity. Only the next request changes, never buffered data.
function adaptiveLoader(DefaultLoader, video, source, ceiling, signal) {
  const stem = location.origin + source.split("?")[0] + "?convert=";
  const begin = previewPace(video, ceiling, signal);
  return class extends DefaultLoader {
    load(context, config, callbacks) {
      if (signal.aborted) return callbacks.onAbort(this.stats, context, null);
      const { sn, duration } = context.frag ?? {};
      if (!Number.isInteger(sn) || sn < 0 || sn >= 3600 || context.url !== stem + sn) {
        return callbacks.onError({ code: 400, text: "Unexpected preview segment" }, context, null, this.stats);
      }
      const cut = begin(sn);
      const url = context.url + (cut.height === 360 ? "" : `&height=${cut.height}`);
      return super.load({ ...context, url }, config, {
        ...callbacks,
        onSuccess(response, stats, ...rest) {
          cut.heard(stats, duration);
          callbacks.onSuccess(response, stats, ...rest);
        },
      });
    }
  };
}

export async function playConverted({
  video, source, autoHeight, revoke, paused, signal: session, current: active, releasePlayer, stop, closed, original,
}) {
  // A failed conversion ends all HLS work. The selection stays live only
  // while the same preview is open and the download is still available.
  const conversion = new AbortController();
  const { signal } = conversion;
  session.addEventListener("abort", () => conversion.abort(), { once: true });
  const current = () => !signal.aborted && active();
  const failed = code => {
    if (!current()) return;
    const focused = document.activeElement === video;
    conversion.abort();
    releasePlayer();
    const reason = code === 422 ? "H.264 preview conversion does not support this file."
      : code === 504 ? "H.264 preview conversion timed out." : "Could not convert this preview.";
    closed.textContent = reason + " The original video starts from the beginning. ";
    announce(closed.textContent);
    let pending = true;
    const choose = action => () => {
      if (!pending || !active()) return;
      pending = false;
      closed.replaceChildren();
      return action();
    };
    const retry = h("button", { type: "button", class: "quiet", onclick: choose(original) }, "Try original video");
    closed.append(retry, " ", h("button", { type: "button", class: "quiet", onclick: choose(stop) }, "Dismiss"));
    if (focused) retry.focus();
  };
  video.addEventListener("error", failed, { once: true, signal });
  try {
    const native = video.canPlayType("application/vnd.apple.mpegurl");
    // Some browsers support both. Only an explicit Auto selection takes
    // precedence over native playback, falling back before the first load.
    const Hls = native && !autoHeight ? null : (await import(HLS_MODULE).catch(() => null))?.default;
    if (!current()) return;
    if (!Hls?.isSupported()) {
      if (!native) return failed();
      video.src = source;
    } else {
      const options = { enableWorker: false, autoStartLoad: !paused };
      // A timed-out playlist has already spent its probe budget. Avoid
      // asking the server to read the same metadata all over again.
      const manifest = Hls.DefaultConfig?.manifestLoadPolicy?.default;
      if (manifest?.errorRetry) {
        const shouldRetry = (_config, _count, _timeout, response, retry) => response?.code !== 504 && retry;
        const errorRetry = { ...manifest.errorRetry, shouldRetry };
        options.manifestLoadPolicy = { default: { ...manifest, errorRetry } };
      }
      if (autoHeight) {
        options.fLoader = adaptiveLoader(Hls.DefaultConfig.loader, video, source, autoHeight, signal);
        options.maxBufferLength = 16;
        options.maxMaxBufferLength = 24;
        options.backBufferLength = 12;
      }
      const player = new Hls(options);
      signal.addEventListener("abort", () => player.destroy(), { once: true });
      player.on(Hls.Events.ERROR, (_, data) => {
        if (!current()) return;
        const code = data.response?.code;
        if ([401, 403, 404, 409, 410].includes(code)) return revoke(code);
        // hls.js retries a segment that timed out. An unsupported file
        // stays unsupported.
        if (code === 422 || data.fatal) failed(code);
      });
      if (paused) video.addEventListener("play", () => player.startLoad(), { once: true, signal });
      player.loadSource(source);
      if (current()) player.attachMedia(video);
    }
    if (current() && !paused) video.play().catch(() => {});
  } catch { failed(); }
}
