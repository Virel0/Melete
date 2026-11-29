// Auto quality (src/web/auto-quality.js): what it picks for a speed, how it measures one, and
// how a stall lowers it, against stand-ins for fetch, storage, the clock and the video. Run by
// tests/web_logic.rs: `node --test tests/web/auto-quality.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/auto-quality.js", import.meta.url), "utf8");
const { AUTO, HEADROOM, autoQuality, bufferedEnd, fileRate, fitting, grewAt, keepSpeed, keptSpeed, lower, probe } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const M = 1_000_000;
const RUNGS = [40 * M, 20 * M, 10 * M, 6 * M, 3 * M];

function memory() {
  const kept = new Map();
  return { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
}

function video() {
  const heard = {};
  return { addEventListener: (type, fn) => (heard[type] ??= []).push(fn), fire: (type) => heard[type]?.forEach((fn) => fn()) };
}

// A fetch answering with `chunks` bytes each, one per `every` ms of the stand-in clock.
function slowFetch(clock, { chunks, every, ok = true }) {
  const asked = [];
  const fetcher = async (url, init) => {
    asked.push({ url, range: init.headers.Range });
    let i = 0;
    return {
      ok,
      body: {
        getReader: () => ({
          read: async () => {
            if (init.signal.aborted) throw new Error("aborted");
            if (i >= chunks.length) return { done: true };
            clock.t += every;
            return { done: false, value: new Uint8Array(chunks[i++]) };
          },
        }),
      },
    };
  };
  return { fetcher, asked };
}

test("the file plays as it is when it fits the speed with headroom, else the highest rung that fits", () => {
  // 50 Mbps leaves 35: a 30 Mbps file plays as it is.
  assert.equal(fitting(50 * M, 30 * M, RUNGS), null);
  // 50 Mbps, a 60 Mbps file: held to 20, the highest under 35.
  assert.equal(fitting(50 * M, 60 * M, RUNGS), 20 * M);
  // A phone on a slow connection: 9 Mbps leaves 6.3.
  assert.equal(fitting(9 * M, 25 * M, RUNGS), 6 * M);
  // Slower than the lowest rung needs: the lowest, rather than nothing.
  assert.equal(fitting(1 * M, 25 * M, RUNGS), 3 * M);
  // A file whose rate isn't known never plays as it is on a measured speed.
  assert.equal(fitting(100 * M, null, RUNGS), 40 * M);
  // The speed unknown (the measuring fetch refused): the middle rung.
  assert.equal(fitting(null, 25 * M, RUNGS), 10 * M);
});

test("a step down is the next rung below what plays", () => {
  assert.equal(lower(20 * M, 60 * M, RUNGS), 10 * M);
  // Playing as it is, a 15 Mbps file: 10, below the file's own rate.
  assert.equal(lower(null, 15 * M, RUNGS), 10 * M);
  assert.equal(lower(null, null, RUNGS), 40 * M);
  assert.equal(lower(3 * M, 60 * M, RUNGS), null);
});

test("a kept speed stands for ten minutes", () => {
  const store = memory();
  keepSpeed(store, 12 * M, 1_000);
  assert.equal(keptSpeed(store, 1_000 + 9 * 60_000), 12 * M);
  assert.equal(keptSpeed(store, 1_000 + 11 * 60_000), null);
  store.setItem("melete.speed", "not json");
  assert.equal(keptSpeed(store, 1_000), null);
  assert.equal(keptSpeed(null), null);
});

test("measuring counts from the first byte and stops at its size", async () => {
  const clock = { t: 0 };
  // Ten 200 kB chunks, 40 ms apart: 2 MB in 360 ms after the first, about 44 Mbps.
  const { fetcher, asked } = slowFetch(clock, { chunks: Array(12).fill(200_000), every: 40 });
  const speed = await probe("/api/v1/stream/t", { fetcher, now: () => clock.t });
  assert.equal(Math.round(speed / 1e5), Math.round((2_000_000 * 8 * 1000) / 360 / 1e5));
  assert.deepEqual(asked, [{ url: "/api/v1/stream/t", range: "bytes=0-1999999" }]);
});

test("measuring stops at its time limit and counts what came", async () => {
  const clock = { t: 0 };
  const { fetcher } = slowFetch(clock, { chunks: Array(50).fill(50_000), every: 100 });
  const speed = await probe("/s", { fetcher, now: () => clock.t, wait: 5 });
  // Stopped by the timer before the size: a number from what came, not null.
  assert.ok(speed > 0 && speed < 50 * M, `${speed}`);
});

test("a refused or failed measuring fetch says the speed isn't known", async () => {
  const clock = { t: 0 };
  assert.equal(await probe("/s", { fetcher: slowFetch(clock, { chunks: [], every: 1, ok: false }).fetcher, now: () => clock.t }), null);
  assert.equal(await probe("/s", { fetcher: async () => { throw new TypeError("offline"); }, now: () => clock.t }), null);
});

test("auto starts at what the kept speed fits, and a stall lowers it a step, says so and reloads", async () => {
  const store = memory();
  let t = 0;
  keepSpeed(store, 9 * M, t);
  const v = video();
  const applied = [];
  let reloads = 0;
  const said = [];
  const auto = autoQuality({ video: v, chosen: AUTO, rungs: RUNGS, fileBits: () => 25 * M, url: () => assert.fail("a fresh kept speed needs no measuring"), apply: (bits) => applied.push(bits), reload: () => reloads++, say: (text) => said.push(text), storage: store, now: () => t });
  await auto.start();
  assert.deepEqual(applied, [6 * M]);
  assert.equal(auto.chosen(), AUTO);
  // A stall as the stream starts is the start, not the connection.
  v.fire("loadstart");
  t += 3_000;
  assert.equal(auto.stalled(), false);
  t += 10_000;
  assert.equal(auto.stalled(), true);
  assert.deepEqual(applied, [6 * M, 3 * M]);
  assert.equal(reloads, 1);
  assert.deepEqual(said, ["Lowered to 3 Mbps: the connection couldn't keep up."]);
  // The next video starts at the lowered rung.
  assert.equal(keptSpeed(store, t), Math.round((3 * M) / HEADROOM));
  // As low as it goes: nothing more to do, and the card offers what it can.
  t += 20_000;
  assert.equal(auto.stalled(), false);
  assert.equal(reloads, 1);
});

test("auto with no kept speed measures the stream first", async () => {
  const store = memory();
  const clock = { t: 0 };
  const { fetcher } = slowFetch(clock, { chunks: Array(10).fill(200_000), every: 100 });
  const applied = [];
  const measure = (url) => probe(url, { fetcher, now: () => clock.t });
  const auto = autoQuality({ video: video(), chosen: AUTO, rungs: RUNGS, fileBits: () => 60 * M, url: async () => "/s", apply: (bits) => applied.push(bits), reload: () => {}, storage: store, now: () => 0, measure });
  await auto.start();
  // 2 MB in 900 ms after the first: about 17.8 Mbps, room for 12.4: held to 10.
  assert.deepEqual(applied, [10 * M]);
  assert.ok(keptSpeed(store, 0) > 17 * M);
});

test("a quality chosen by hand holds through stalls, and choosing Auto again picks from the speed", async () => {
  const store = memory();
  keepSpeed(store, 100 * M, 0);
  const applied = [];
  let reloads = 0;
  const auto = autoQuality({ video: video(), chosen: 20 * M, rungs: RUNGS, fileBits: () => 30 * M, url: () => "/s", apply: (bits) => applied.push(bits), reload: () => reloads++, storage: store, now: () => 60_000 });
  await auto.start();
  assert.deepEqual(applied, [20 * M]);
  assert.equal(auto.chosen(), 20 * M);
  assert.equal(auto.stalled(), false);
  assert.equal(reloads, 0);
  await auto.choose(null);
  assert.equal(auto.chosen(), null);
  await auto.choose(AUTO);
  assert.equal(auto.chosen(), AUTO);
  // 100 Mbps fits the 30 Mbps file as it is.
  assert.deepEqual(applied, [20 * M, null, null]);
});

test("converted segments as they come ease the kept speed toward theirs", () => {
  const store = memory();
  keepSpeed(store, 10 * M, 0);
  const auto = autoQuality({ video: video(), chosen: AUTO, rungs: RUNGS, fileBits: () => null, url: () => "/s", apply: () => {}, reload: () => {}, storage: store, now: () => 0 });
  // 2.5 MB in 1 s from its first byte: 20 Mbps, eased in by 0.3.
  auto.heard({ loaded: 2_500_000, loading: { start: 0, first: 500, end: 1_500 } });
  assert.equal(keptSpeed(store, 0), 13 * M);
  // Too small to say much, or no timing: left alone.
  auto.heard({ loaded: 50_000, loading: { start: 0, first: 1, end: 2 } });
  auto.heard({ loaded: 3_000_000, loading: { start: 0, first: 5, end: 5 } });
  auto.heard(undefined);
  assert.equal(keptSpeed(store, 0), 13 * M);
});

test("the file's rate is its probe's, else its size over its length", () => {
  assert.equal(fileRate({ size: 1, media: { bit_rate: 8 * M, duration_seconds: 10 } }), 8 * M);
  assert.equal(fileRate({ size: 10_000_000, media: { bit_rate: null, duration_seconds: 10 } }), 8 * M);
  assert.equal(fileRate({ size: 10_000_000, media: null }), null);
  assert.equal(fileRate(null), null);
});

// A video whose buffer runs from `start` to `end` seconds, playing at `currentTime`.
function buffering(ranges, currentTime) {
  const v = video();
  v.currentTime = currentTime;
  v.buffered = { length: ranges.length, start: (i) => ranges[i][0], end: (i) => ranges[i][1] };
  return v;
}

test("the buffer's end is the range the video is in", () => {
  assert.equal(bufferedEnd(buffering([[0, 4], [10, 30]], 12)), 30);
  // Just before a range, as after a seek: that range.
  assert.equal(bufferedEnd(buffering([[10, 30]], 9.7)), 30);
  assert.equal(bufferedEnd(buffering([[0, 4]], 12)), null);
  assert.equal(bufferedEnd(buffering([], 0)), null);
});

test("the buffer's growth says the speed: seconds of video, times their bits, over the time", () => {
  // A 25 Mbps stream growing 0.8 s of video in 5 s: 4 Mbps.
  assert.equal(Math.round(grewAt([[1_000, 20], [6_000, 20.8]], 25 * M, 6_000)), 4 * M);
  // Only the last 8 s count: the first sample is too old, so from 3 s.
  assert.equal(Math.round(grewAt([[0, 0], [3_000, 10], [7_000, 10.8], [11_000, 11.6]], 25 * M, 11_000)), 5 * M);
  // Too short a span, nothing seen, or the rate not known: not told.
  assert.equal(grewAt([[5_000, 1], [6_000, 2]], 25 * M, 6_000), null);
  assert.equal(grewAt([], 25 * M, 6_000), null);
  assert.equal(grewAt([[1_000, 20], [6_000, 21]], null, 6_000), null);
});

test("a stall drops straight to what the buffer's growth fits, not a step at a time", async () => {
  const store = memory();
  let t = 0;
  keepSpeed(store, 100 * M, t);
  const v = buffering([[0, 20]], 19);
  const applied = [];
  const said = [];
  const auto = autoQuality({ video: v, chosen: AUTO, rungs: RUNGS, fileBits: () => 25 * M, url: () => "/s", apply: (bits) => applied.push(bits), reload: () => {}, say: (text) => said.push(text), storage: store, now: () => t });
  await auto.start();
  // Fast at the start: the 25 Mbps file as it is.
  assert.deepEqual(applied, [null]);
  v.fire("loadstart");
  // Then the connection drops to 4 Mbps: the buffer grows 0.16 s of video a second.
  t = 20_000;
  for (let i = 0; i <= 5; i++) {
    v.buffered = { length: 1, start: () => 0, end: () => 20 + 0.16 * i };
    v.fire("progress");
    t += 1_000;
  }
  t -= 1_000;
  assert.equal(auto.stalled(), true);
  // 4 Mbps leaves 2.8: the lowest, 3, at once rather than 20, then 10, then 6.
  assert.deepEqual(applied, [null, 3 * M]);
  assert.deepEqual(said, ["Lowered to 3 Mbps: the connection couldn't keep up."]);
  assert.equal(Math.round(keptSpeed(store, t) / 1e5), 40);
});

test("a stall with the buffer still fast is still at least a step", async () => {
  const store = memory();
  let t = 0;
  keepSpeed(store, 100 * M, t);
  const v = buffering([[0, 20]], 19);
  const applied = [];
  const auto = autoQuality({ video: v, chosen: AUTO, rungs: RUNGS, fileBits: () => 25 * M, url: () => "/s", apply: (bits) => applied.push(bits), reload: () => {}, storage: store, now: () => t });
  await auto.start();
  t = 20_000;
  for (let i = 0; i <= 4; i++) {
    v.buffered = { length: 1, start: () => 0, end: () => 20 + 2 * i };
    v.fire("progress");
    t += 1_000;
  }
  assert.equal(auto.stalled(), true);
  assert.deepEqual(applied, [null, 20 * M]);
});
