import { h } from "/web/lib.js";

// TimeRanges can contain an earlier and a later island after a seek. Only
// report media the browser can play from the current position without a gap.
export function secondsAhead(video) {
  const ranges = video.buffered;
  for (let i = 0; i < ranges.length; ++i) {
    if (ranges.start(i) <= video.currentTime && video.currentTime < ranges.end(i)) {
      return ranges.end(i) - video.currentTime;
    }
  }
  return 0;
}

// A failed startup might be an unsupported format. Only extend the
// retry window after progress or an explicit pending MP4 range.
export function retryPlan({ played, tail, attempts, deferred, progressed, reopens, minimum }) {
  const delays = [2, 4, 8, 16, 30, 45];
  // Two confirmed waits followed by failed reopens can mean the same
  // piece is still missing. Spread the last checks over a few minutes.
  // Do not slow a stream that moved on or a failed access check.
  if (deferred === 2 && !progressed && reopens + deferred === attempts) {
    delays[4] = 60;
    delays[5] = 120;
  }
  // A confirmed gap consumed a check without reopening. Only a player
  // that made progress after a reload can use those missed attempts.
  const limit = played || tail ? delays.length + (progressed ? deferred : 0) : 3;
  return { limit, delay: Math.max(delays[attempts] ?? 45, minimum) };
}

// Compare new playable media with media consumed, so a bitrate change
// affects the next refill without sending a playhead or estimating file size.
export function refillPlan() {
  let sample, extra = 0, stalls = 0, reserve = 0;
  function clear() {
    sample = null;
    extra = stalls = reserve = 0;
  }
  function observe(time, ahead, played, speed) {
    if (!Number.isFinite(speed) || speed <= 0) return clear();
    if (played >= 20 * speed) stalls = 0;
    let pace;
    if (sample) {
      const consumed = time - sample.time;
      if (consumed < 2 * speed) return;
      const ratio = (time + ahead - sample.edge) / consumed;
      extra = ratio <= 0.5 ? 2 : ratio < 0.9 ? 1 : 0;
      // A shared link may still deliver steadily below playback speed.
      // Only after two such windows budget the shortfall until twenty
      // seconds of smooth play resets the stall count. Use the faster
      // window so a temporary dip or a missing piece cannot set the goal.
      if (ratio > 0 && ratio < 0.9) pace = ratio;
      reserve = pace && sample.pace ? Math.ceil(20 * (1 - Math.max(pace, sample.pace))) : 0;
    }
    sample = { time, edge: time + ahead, pace };
  }
  function target(ahead) {
    if (!sample) return {};
    const normal = 3 + 2 * stalls + extra;
    const seconds = Math.min(9, Math.max(normal, reserve));
    const extend = stalls > 0 || reserve > normal;
    stalls = Math.min(3, stalls + 1);
    sample = null;
    extra = reserve = 0;
    return { seconds, growth: extend ? refillGrowth(ahead, stalls === 1 ? normal : null) : null };
  }
  return { observe, target, clear };
}

// Give a growing reserve up to two seconds after its last advance, never
// more than twelve in all. If delivery recovers, the original three seconds
// can suffice. Two quick advances may be part of the same late piece.
// Ask for enough new video to cover the wait up to that burst. Freeze
// the goal there so a slow connection need not chase a moving target.
function refillGrowth(initial, ordinary) {
  const start = performance.now();
  let best = initial, advanced = -Infinity, fast = 0, waitAtBurst, surplus;
  function recovered(ahead, speed) {
    const gain = (ahead - best) / speed;
    if (gain < 0.25) return false;
    const now = performance.now();
    const elapsed = (now - advanced) / 1000;
    if (elapsed >= 2) waitAtBurst = null;
    // The shared link can clear during a first refill. Once the original
    // goal is met, two continuous seconds outpacing playback suffice.
    if (elapsed >= 2 || gain <= elapsed) surplus = now;
    if (ordinary && now - surplus >= 2000 && ahead >= Math.ceil(ordinary * speed)) return true;
    fast = gain >= Math.max(0.4, 1.25 * elapsed) ? fast + 1 : 0;
    advanced = now;
    best = ahead;
    if (ahead < 3 * speed) return false;
    if (fast >= 2) waitAtBurst ??= (now - start) / 1000;
    return waitAtBurst != null && (ahead - initial) / speed >= waitAtBurst;
  }
  const delay = () => Math.min(start + 12000, advanced + 2000) - performance.now();
  return { recovered, delay };
}

// A paused viewer can explicitly check readiness. Native playback and
// our normal refill/retry logic always have precedence over this advice.
export function watchReadiness(video, signal, current, wanted) {
  const check = h("button", { type: "button", class: "quiet" }, "Check readiness");
  const build = h("button", { type: "button", class: "quiet" }, "Build startup buffer");
  const stop = h("button", { type: "button", class: "quiet", hidden: true }, "Stop check");
  const hint = "Both checks can load video. For uneven streams, aim for 24–45 s. Your browser controls how much it downloads.";
  const message = h("span", { class: "note" }, hint);
  // The message counts every second. A screen reader hears only when what's happening changes.
  const spoken = h("span", { class: "visually-hidden", role: "status" });
  const warning = h("span", { class: "note", role: "status", hidden: true });
  const row = h("div", { class: "form-actions" }, check, build, stop, message, warning, spoken);
  let probe, offer, samples = [];
  // The Downloads page already refreshes. Keep only a short sequence of
  // percentages for this player. They say nothing about holes near a seek.
  let downloading = false, points = [];
  function observeDownload({ state, progress }) {
    if (!current() || signal.aborted) return;
    downloading = state === "downloading";
    const now = performance.now() / 1000;
    const last = points.at(-1);
    if (!downloading || !Number.isFinite(progress) || progress < 0 || progress >= 100) {
      points = [];
    } else {
      if (last && (progress < last.progress || now - last.time > 25)) points = [];
      if (!points.length || now - last.time >= 5) points.push({ time: now, progress });
      while (points[0].time < now - 60) points.shift();
    }
    update();
  }
  function fallingBehind(now) {
    if (points.length < 3) return false;
    const first = points[0], last = points.at(-1);
    const span = last.time - first.time;
    if (span < 20 || now - last.time > 25) return false;
    const gain = last.progress - first.progress;
    if (gain === 0) return span >= 30;
    const remaining = (video.duration - video.currentTime) / video.playbackRate;
    if (!Number.isFinite(remaining) || remaining <= 0) return false;
    // Compare the time to finish the whole torrent with time left to play.
    // Leave room for rounding, bursty arrivals and page refresh jitter.
    return (100 - last.progress) * span / gain > remaining * 1.15 + 10;
  }
  function showWarning(behind) {
    if (warning.hidden === !behind) return;
    warning.hidden = !behind;
    warning.textContent = behind
      ? "The torrent may take longer to finish than the video has left to play. The buffer can run out. Consider waiting."
      : "";
    row.hidden = warning.hidden && check.hidden && stop.hidden && !message.textContent;
  }
  function display(text, say = text || "") {
    const idle = !wanted() && video.paused && !video.error && !video.ended && !video.seeking;
    check.hidden = !idle || !!probe;
    build.hidden = check.hidden;
    stop.hidden = !probe;
    const label = text || (idle ? hint : "");
    row.hidden = check.hidden && stop.hidden && !label && warning.hidden;
    if (message.textContent !== label) message.textContent = label;
    if (spoken.textContent !== say) spoken.textContent = say;
  }
  function finish(text, next) {
    const back = document.activeElement === stop && probe?.button;
    if (probe) {
      clearTimeout(probe.timer);
      video.preload = probe.previous;
      probe = null;
    }
    samples = [];
    offer = next;
    build.textContent = offer ? `Buffer to ${offer.target} s` : "Build startup buffer";
    display(text);
    if (back && !back.hidden && current()) back.focus();
  }
  // Measure delivery from the moving end of the contiguous range. Counting
  // only its length would mistake playback itself for a slower connection.
  function rate(now, edge, speed) {
    const last = samples.at(-1);
    if (last && edge < last.edge - 0.05) samples = [];
    if (!samples.length || now - last.time >= 0.5) samples.push({ time: now, edge });
    while (samples.length && samples[0].time < now - 8) samples.shift();
    const first = samples[0];
    if (!first || now - first.time < 3) return null;
    let growth = 0, latest = first.time;
    for (let i = 1; i < samples.length; i++) {
      if (samples[i].edge > samples[i - 1].edge + 0.05) {
        growth++;
        latest = samples[i].time;
      }
    }
    const ratio = (edge - first.edge) / ((now - first.time) * speed);
    const steady = growth >= 2 && now - latest <= 2;
    return { ratio, steady, stalled: now - latest >= 3 };
  }
  function slowDelivery(start, now, edge, speed) {
    if (!start || now - start.time < 12) return;
    const ratio = (edge - start.edge) / ((now - start.time) * speed);
    if (ratio > 0 && ratio < 0.8) return ratio;
  }
  // A paused browser may stop after a byte limit. At high bitrates
  // this can leave only a few playable seconds. A slow request still
  // has NETWORK_LOADING and gets the full check.
  function loadingPaused(now, edge, cushion) {
    if (video.networkState !== 1 /* NETWORK_IDLE */ || video.readyState < 3 || cushion < 1) {
      probe.idle = null;
      return false;
    }
    if (probe.idle?.edge !== edge) probe.idle = { edge, since: now };
    return now - probe.idle.since >= 3;
  }
  function reportPause(cushion) {
    const retry = probe.target > 24 && probe.target < 90 ? { minimum: cushion, target: probe.target } : null;
    finish(`Your browser paused loading with ${Math.floor(cushion)} s buffered at this speed. Playback may stall.`, retry);
  }
  // A pair of fast segments can precede a long wait for the third. Aim
  // to cover two observed delivery gaps, bounded even for a stalled file.
  // Initial loading before there is any playable data is not a gap.
  function reserve(now, edge, cushion) {
    const extended = probe.target === 90;
    // Exclude the initial connection and any reserve loaded before this check.
    if (edge < probe.edge - 0.05) {
      probe.baseline = probe.advanced = null;
      probe.cold = false;
      if (!extended) probe.target = 24;
    }
    // A top-up that already has the eight-second readiness cushion
    // keeps the ordinary target. Only a cold start needs more protection.
    if (cushion < 8) probe.cold = true;
    if (cushion > 0) probe.baseline ??= { time: now, edge, advances: 0 };
    const slow = slowDelivery(probe.baseline, now, edge, video.playbackRate);
    if (!extended && probe.advanced != null) {
      const gap = now - probe.advanced;
      probe.target = Math.min(45, Math.max(probe.target, Math.ceil(gap * 2)));
    }
    if (cushion > 0 && (probe.advanced == null || edge > probe.edge + 0.05)) {
      if (probe.advanced != null) probe.baseline.advances++;
      probe.advanced = now;
      probe.edge = edge;
      if (!extended && probe.cold && slow && probe.baseline.advances >= 2) {
        // Cover a minute of expected shortfall, but never plan beyond
        // what this rate could load within the original one-minute check.
        const shortfall = Math.ceil(60 * (1 - slow));
        const reachable = Math.floor(cushion + Math.max(0, 60 - (now - probe.start)) * slow);
        probe.target = Math.max(probe.target, Math.min(45, shortfall, reachable));
      }
    }
    if (video.readyState >= 3 && cushion >= probe.target) {
      const more = !extended && cushion < 90;
      const extra = more ? " Buffering to 90 s or the end can use more data." : "";
      const advice = downloading ? "Missing pieces can still interrupt playback."
        : slow ? "Video arrived slower than playback. Waiting longer may help." : "Press Play when ready.";
      return finish(`Startup buffer ready. At least ${probe.target} s at this speed. ${advice}${extra}`,
        more ? { minimum: probe.target, target: 90 } : null);
    }
    if (loadingPaused(now, edge, cushion)) return reportPause(cushion);
    if (now - probe.start >= (extended ? 120 : 60)) {
      const seconds = Math.floor(cushion);
      const progress = `${seconds} of ${probe.target} s buffered at this speed.`;
      // A retry after a long gap starts a new check only on a click.
      // Keep its raised target while this paused reserve survives.
      const retry = !extended && probe.target > 24 && seconds > 0 && video.readyState >= 3
        ? { minimum: cushion, target: probe.target } : null;
      const advice = retry ? "Another check can load more video." : "Try Play or check again later.";
      const reason = cushion >= probe.target ? "Playback not confirmed." : "Startup target not reached.";
      return finish(`${reason} ${progress} ${advice}`, retry);
    }
    if (cushion >= probe.target) return display("Buffer loaded. Waiting for the browser to confirm playback…");
    display(`Building startup buffer · ${Math.floor(cushion)} of ${probe.target} s at this speed. You can press Play now.`,
      "Building startup buffer. You can press Play now.");
  }
  // Preload is only a hint. Drop the offer if the paused browser evicts
  // the reserve or fills it on its own. This never requests more data.
  function canExtend() {
    const ahead = secondsAhead(video);
    const seconds = ahead / video.playbackRate;
    return video.readyState >= 3 && seconds >= offer.minimum && seconds < offer.target &&
      (!Number.isFinite(video.duration) || video.currentTime + ahead < video.duration);
  }
  function update() {
    if (!current() || video.seeking || video.error || video.ended) return;
    const now = performance.now() / 1000;
    const speed = video.playbackRate;
    const ahead = video.readyState ? secondsAhead(video) : 0;
    const edge = video.currentTime + ahead;
    const complete = ahead > 0 && Number.isFinite(video.duration) && edge >= video.duration;
    if (!Number.isFinite(speed) || speed <= 0) {
      showWarning(false);
      return finish(probe ? "Choose a forward playback speed to check readiness." : "");
    }
    const behind = !complete && fallingBehind(now);
    showWarning(behind);
    if (!probe && offer && !canExtend()) return finish();
    if (!probe && (!wanted() || video.paused)) return;
    // Never load more automatically. Only an explicit startup check may
    // use the upper end of its normal 24–45 second target range.
    if (behind && probe?.target && probe.target < 45) probe.target = 45;
    const measured = rate(now, edge, speed);
    const cushion = ahead / speed;
    if (!probe) {
      const shrinking = measured && (measured.stalled || measured.ratio < 0.9) && cushion < 8;
      display(!complete && shrinking ? "Buffer running low. Pause to let more video arrive." : "");
      return;
    }
    if (video.readyState >= 3 && complete) return finish("Buffered to the end. Press Play when ready.");
    if (probe.target) return reserve(now, edge, cushion);
    if (cushion >= 20 && video.readyState >= 3) {
      return finish("At least 20 seconds buffered at this speed. Delivery may still vary.");
    }
    if (video.readyState >= 3 && cushion >= 8 && measured?.steady && measured.ratio >= 1.2) {
      return finish(downloading ? "The browser filled quickly. Missing pieces may still interrupt playback."
        : "Ready to try. Recent delivery was faster than playback.");
    }
    if (loadingPaused(now, edge, cushion)) return reportPause(cushion);
    if (now - probe.start >= 20) {
      return finish(!ahead ? "No playable buffer yet. Try Play or check again later."
        : "Readiness uncertain. Try Play or check again later.");
    }
    display(measured && measured.ratio < 1 && ahead > 0
      ? "Delivery is slower than playback. Waiting for a larger buffer…"
      : "Checking for a continuous buffer at this playback speed…");
  }
  function tick() {
    if (!current() || video.seeking || video.error || video.ended || !video.paused || wanted()) return finish();
    update();
    if (probe) probe.timer = setTimeout(tick, 1000);
  }
  function start(button, target) {
    if (probe || !current() || wanted() || !video.paused || video.error || video.seeking || video.ended) return;
    samples = [];
    const focused = document.activeElement === button;
    probe = { previous: video.preload, start: performance.now() / 1000, button, target };
    tick();
    if (probe && focused) stop.focus();
    if (probe) video.preload = "auto";
  }
  check.addEventListener("click", () => start(check, 0), { signal });
  build.addEventListener("click", event => {
    if (probe || (offer && event.detail > 1)) return;
    if (offer && !canExtend()) return finish();
    start(build, offer?.target ?? 24);
  }, { signal });
  stop.addEventListener("click", () => finish(), { signal });
  for (const event of ["progress", "canplay", "timeupdate"]) video.addEventListener(event, update, { signal });
  for (const event of ["play", "pause", "seeking", "seeked", "ratechange", "ended", "error", "emptied"]) {
    video.addEventListener(event, () => {
      showWarning(false);
      finish();
    }, { signal });
  }
  signal.addEventListener("abort", () => finish(), { once: true });
  return { row, observeDownload, clear: () => finish() };
}

// A converted preview has no fixed bit rate. Time to first byte includes the
// server opening, reading and converting a cut. Body delivery measures the
// connection separately. Both must leave room for the next cut to cost more.
export function previewPace(video, ceiling, signal) {
  let height = 360, fast = 0, hold = 0, last, generation = 0;
  function reset() {
    generation++;
    height = 360;
    last = undefined;
    fast = 0;
    hold = 2;
  }
  video.addEventListener("seeking", reset, { signal });
  video.addEventListener("waiting", () => {
    if (!video.paused && video.currentTime > 0) reset();
  }, { signal });

  function observe(stats, duration) {
    const { start, first, end } = stats?.loading ?? {};
    const bytes = stats?.loaded, speed = video.playbackRate;
    if (![start, first, end, bytes, duration, speed].every(Number.isFinite) ||
        start < 0 || first < start || end < first || end === start || bytes <= 0 ||
        duration <= 0 || speed <= 0 || stats.aborted || stats.retry) return reset();
    const budget = 1000 * duration / speed;
    if (end - start >= budget) return reset();
    if (end - start >= 0.75 * budget) {
      height = height === 1080 ? 720 : 360;
      fast = 0;
      hold = 2;
      return;
    }
    if (hold) {
      hold--;
      return;
    }

    // Estimate the extra pixels conservatively. Very short transfers and
    // nearly static pictures say little about the next scene.
    const next = height === 360 ? 720 : 1080;
    const ratio = (next / height) ** 2;
    const bitsPerMs = bytes * 8 / Math.max(25, end - first);
    const bits = Math.max(bytes * 8 * ratio, duration * (next === 720 ? 4e6 : 8e6));
    const estimate = (first - start) * ratio + bits / bitsPerMs;
    if (next <= ceiling && bytes >= 65536 && secondsAhead(video) >= 2 * speed && estimate <= 0.6 * budget) {
      if (++fast === 2) {
        height = next;
        fast = 0;
      }
    } else fast = 0;
  }
  return sn => {
    if (last !== undefined && sn !== last + 1) reset();
    last = sn;
    const ticket = ++generation;
    return {
      height,
      heard(stats, duration) {
        if (ticket === generation && !signal.aborted) observe(stats, duration);
      },
    };
  };
}

// Missing pieces and transport failures need different advice. Only the
// server can confirm a backup passed verification. Lose the advice rather
// than reconnecting or interrupting a working video.
export function watchPieces(video, path, signal, current, observePiece) {
  const label = h("span", { role: "status", class: "note", hidden: true });
  let source, timer;
  function clear() {
    observePiece(false);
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
      observePiece(event.data === "waiting");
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
