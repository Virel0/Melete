// Auto quality: the stream asked for fits what the connection brings. How fast this server's
// video arrives is measured, not guessed from the kind of connection (most browsers don't say,
// and Wi-Fi can be slower than cellular): the start of the file fetched for a moment before it
// plays, then each converted segment as it comes. The file plays as it is when it fits with
// headroom, else held to the highest quality that does. A stall while playing lowers it at
// once, to what the speed the buffer grew at fits (at least a step); it goes back up only at
// the next video, as each change restarts the stream for a moment. A quality chosen by hand
// stays as chosen. In a watch party each device's quality is its own, as its volume is, so a
// slow one lowers its own stream rather than holding everyone.
//
// No imports: tests/web/auto-quality.test.mjs loads it as it is.

// The choice that means Auto, beside a limit in bits a second or null for Original.
export const AUTO = "auto";

// The share of the measured speed a stream may take: the rest is room for the speed to dip.
export const HEADROOM = 0.7;

// The measured speed kept in this browser, and how long it stands for the next video before
// it's measured again.
const SPEED_KEY = "melete.speed";
const FRESH_MS = 10 * 60 * 1000;

// The measuring fetch: this much of the file, or what came in this long.
const PROBE_BYTES = 2_000_000;
const PROBE_MS = 1500;

// A stall this soon after the stream (re)starts is the start itself, a conversion getting
// going, not the connection; nor is one this soon after the last lowering.
const SETTLE_MS = 10_000;

// A converted segment smaller than this says little about the speed.
const SEGMENT_BYTES = 200_000;

// How far back the buffer's growth is looked at for the speed a stall shows, and the least
// span that says anything.
const GROWTH_MS = 8000;
const GROWTH_LEAST_MS = 2000;

// The end of what's buffered from where the video is, in seconds of video; null when nothing is.
export function bufferedEnd(video) {
  const b = video.buffered;
  for (let i = 0; i < (b?.length ?? 0); i++) {
    if (b.start(i) <= video.currentTime + 0.5 && b.end(i) >= video.currentTime) return b.end(i);
  }
  return null;
}

// The speed the stream came at, from `seen` ([ms, buffered end] as it grew) over the last
// GROWTH_MS before `at`, a stream of `bits` a second: seconds of video buffered, times their
// bits, over the time they took. Null when that can't be told.
export function grewAt(seen, bits, at) {
  const from = seen.find(([ms]) => at - ms <= GROWTH_MS);
  const last = seen.at(-1);
  if (!from || !last || !bits || last[0] - from[0] < GROWTH_LEAST_MS) return null;
  return Math.max(0, ((last[1] - from[1]) * bits * 1000) / (last[0] - from[0]));
}

// This browser's storage, or null where even asking for it throws (site data blocked).
function browserStorage() {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

// Bits a second, from `bytes` that took `ms`.
export const rate = (bytes, ms) => (ms > 0 ? (bytes * 8 * 1000) / ms : null);

// The limit Auto asks for at `speed` bits a second: null (the file as it is) when the file's
// own rate `fileBits` fits with headroom, else the highest of `rungs` (highest first) that
// fits, else the lowest. With the speed unknown, the middle rung.
export function fitting(speed, fileBits, rungs) {
  if (speed == null) return rungs[Math.floor(rungs.length / 2)];
  const room = speed * HEADROOM;
  if (fileBits != null && fileBits <= room) return null;
  return rungs.find((r) => r <= room) ?? rungs.at(-1);
}

// A step down from `limit` (null: the file as it is, at `fileBits`): the next lower rung, or
// null when it's at the lowest already.
export function lower(limit, fileBits, rungs) {
  const now = limit ?? fileBits ?? Infinity;
  return rungs.find((r) => r < now) ?? null;
}

// The speed kept in this browser while it's fresh, else null.
export function keptSpeed(storage, now = Date.now()) {
  try {
    const kept = JSON.parse(storage?.getItem(SPEED_KEY) ?? "null");
    return kept && Number.isFinite(kept.bits) && now - kept.at < FRESH_MS ? kept.bits : null;
  } catch {
    return null;
  }
}

export function keepSpeed(storage, bits, now = Date.now()) {
  try {
    storage?.setItem(SPEED_KEY, JSON.stringify({ bits: Math.round(bits), at: now }));
  } catch {
    // Storage turned off: the next video measures again.
  }
}

// How fast `url` arrives, in bits a second: the start of it fetched, up to PROBE_BYTES, for at
// most PROBE_MS, counted from its first byte (or from the ask when none came). Null when it
// couldn't be fetched (refused, as a file over a cap is, or no connection).
export async function probe(url, { fetcher = fetch, now = () => performance.now(), wait = PROBE_MS } = {}) {
  const stop = new AbortController();
  const asked = now();
  const timer = setTimeout(() => stop.abort(), wait);
  let bytes = 0;
  let first = null;
  try {
    const answer = await fetcher(url, { headers: { Range: `bytes=0-${PROBE_BYTES - 1}` }, signal: stop.signal, cache: "no-store" });
    if (!answer.ok || !answer.body) return null;
    const reader = answer.body.getReader();
    while (bytes < PROBE_BYTES) {
      const { done, value } = await reader.read();
      if (done) break;
      first ??= now();
      bytes += value.length;
    }
    stop.abort();
  } catch {
    // Stopped at the time limit: what came by then counts.
    if (!bytes && !stop.signal.aborted) return null;
  } finally {
    clearTimeout(timer);
  }
  return rate(bytes, now() - (first ?? asked)) ?? null;
}

// Auto for one player. `chosen` is the kept choice (AUTO, a limit, or null for Original);
// `rungs` the limits it may pick, highest first; `fileBits()` the file's own rate (it may change,
// as a party moves on); `url()` what to measure; `apply(limit)` sets the limit the next load asks for; `reload()` loads again where
// the video is; `say(text)` tells the viewer; `log` notes for the playback report. `storage`,
// `now` and `measure` (probe) stand in for the browser's in tests.
export function autoQuality({ video, chosen, rungs, fileBits, url, apply, reload, say = () => {}, log = null, storage = browserStorage(), now = Date.now, measure = probe }) {
  let auto = chosen === AUTO;
  let limit = auto ? null : chosen;
  let settled = 0;
  // The buffer as it grows, for the speed a stall shows: while the picture waits, the browser
  // is still fetching, as fast as the connection lets it.
  const seen = [];
  video.addEventListener("loadstart", () => ((settled = now() + SETTLE_MS), (seen.length = 0)));
  video.addEventListener("progress", () => {
    const end = bufferedEnd(video);
    if (end == null) return;
    seen.push([now(), end]);
    if (seen.length > 64) seen.shift();
  });
  const set = (next) => {
    limit = next;
    apply(next);
  };
  return {
    // The choice to show: AUTO, or the limit chosen by hand.
    chosen: () => (auto ? AUTO : limit),
    // The limit to start with: measured for Auto (the kept speed while fresh), else as chosen.
    async start() {
      if (!auto) return set(limit);
      let speed = keptSpeed(storage, now());
      if (speed == null) {
        // Unmeasured when even the link to measure can't be had: playing goes on without it.
        speed = await Promise.resolve().then(url).then(measure).catch(() => null);
        if (speed != null) keepSpeed(storage, speed, now());
      }
      const next = fitting(speed, fileBits(), rungs);
      log?.note("auto_quality", { speed: speed == null ? null : Math.round(speed), limit: next });
      set(next);
    },
    // A choice from the Settings panel: AUTO picks from the speed again, a limit holds as chosen.
    async choose(next) {
      auto = next === AUTO;
      if (auto) {
        await this.start();
      } else {
        set(next);
      }
    },
    // A converted segment arrived (hls.js's stats): the speed it came at is kept, eased in.
    heard(stats) {
      const took = stats?.loading ? stats.loading.end - stats.loading.first : 0;
      if (!stats || stats.loaded < SEGMENT_BYTES || took <= 0) return;
      const fresh = rate(stats.loaded, took);
      const was = keptSpeed(storage, now());
      keepSpeed(storage, was == null ? fresh : was * 0.7 + fresh * 0.3, now());
    },
    // The picture stalled while playing: with Auto, lower at once, and true; false when it's
    // chosen by hand, the stall is the stream starting, or it's as low as it goes. Down to what
    // the speed the buffer grew at fits, in one go, and at least a step.
    stalled() {
      if (!auto || now() < settled) return false;
      const step = lower(limit, fileBits(), rungs);
      if (step == null) return false;
      const speed = grewAt(seen, limit ?? fileBits(), now());
      const next = speed == null ? step : Math.min(step, fitting(speed, null, rungs));
      // The next video starts here too, rather than measuring its way down again.
      keepSpeed(storage, speed ?? next / HEADROOM, now());
      log?.note("auto_quality", { lowered_to: next, speed: speed == null ? null : Math.round(speed) });
      set(next);
      reload();
      say(`Lowered to ${Math.round(next / 1e6)} Mbps: the connection couldn't keep up.`);
      return true;
    },
  };
}

// The file's own rate in bits a second, from its probe, else its size over its length; null
// when neither is known.
export function fileRate(info) {
  const media = info?.media;
  return media?.bit_rate ?? (media?.duration_seconds ? (info.size * 8) / media.duration_seconds : null);
}
