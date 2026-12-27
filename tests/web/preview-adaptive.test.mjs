import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = ["preview-readiness", "preview-buffer"].map(name =>
  readFileSync(new URL(`../../src/web/${name}.js`, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "")).join("\n");
const origin = "https://trial.invalid";
const path = "/api/v1/watch/grab." + "a".repeat(32);
const stem = origin + path + "?convert=";
const h = (tag, attrs, ...children) => ({ tag, ...attrs, children, append(child) { children.push(child); } });
const { adaptiveLoader, conversionQuality } = runInNewContext(source + "\n({ adaptiveLoader, conversionQuality })", {
  h, location: { origin }, mse: { isTypeSupported: () => true },
});

test("automatic conversion is offered only with HD support and needs an explicit choice", () => {
  for (const limit of [360, 720, 1080, 2160, "720", undefined]) {
    const choice = conversionQuality({ hls: true, hls_max_height: limit }, [{ mime: "video/mp4" }]);
    if (![720, 1080].includes(limit)) {
      assert.equal(choice.control, undefined);
      continue;
    }
    const select = choice.control.children[1];
    assert.equal(select.children[0].value, 360);
    assert.equal(choice.autoHeight(), undefined);
    select.value = String(limit);
    assert.equal(choice.suffix(), `&height=${limit}`);
    assert.equal(choice.autoHeight(), undefined);
    select.value = "auto";
    assert.equal(choice.suffix(), "");
    assert.equal(choice.autoHeight(), limit);
  }
});

function player(limit = 1080) {
  const video = Object.assign(new EventTarget(), { currentTime: 5, playbackRate: 1, paused: false,
    buffered: { length: 1, start: () => 0, end: () => 12 } });
  const controller = new AbortController();
  const calls = [], errors = [];
  class DefaultLoader {
    load(ctx, config, callbacks) {
      calls.push(ctx.url);
      this.callbacks = callbacks;
    }
  }
  const Loader = adaptiveLoader(DefaultLoader, video, path + "?convert=main", limit, controller.signal);
  function request(sn, url = stem + sn) {
    const loader = new Loader();
    loader.load({ url, frag: { sn, duration: 4 } }, {}, {
      onSuccess: () => {}, onError: e => errors.push(e.code), onAbort: () => errors.push("aborted"),
    });
    return ({ wait = 75, transfer = 100, bytes = 500_000, retry = 0, aborted = false } = {}) => {
      loader.callbacks.onSuccess({}, { loading: { start: 1, first: 1 + wait, end: 1 + wait + transfer },
        loaded: bytes, retry, aborted });
    };
  }
  return { request, video, calls, errors, close: () => controller.abort() };
}

test("two fast adjacent cuts are needed per step, and each session respects its ceiling", () => {
  for (const limit of [720, 1080]) {
    const p = player(limit);
    for (let n = 0; n < 7; ++n) p.request(n)();
    assert.deepEqual(p.calls, [360, 360, 720, 720, limit, limit, limit].map((height, n) =>
      stem + n + (height === 360 ? "" : `&height=${height}`)));
  }
});

test("first byte delay, transfer speed, thin buffers and playback rate independently block promotion", () => {
  for (const mode of ["wait", "bandwidth", "buffer", "playback"]) {
    const p = player();
    if (mode === "buffer") p.video.buffered.end = () => 5.5;
    if (mode === "playback") p.video.playbackRate = 2;
    const sample = { wait: mode === "wait" ? 800 : 300, transfer: mode === "bandwidth" ? 1000 : 100 };
    for (let n = 0; n < 4; ++n) p.request(n)(sample);
    assert.deepEqual(p.calls, [0, 1, 2, 3].map(n => stem + n), mode);
  }
});

test("slow cuts drop a level and a stall or seek discards stale completions", () => {
  for (const event of ["waiting", "seeking"]) {
    const p = player();
    for (let n = 0; n < 4; ++n) p.request(n)();
    p.request(4)({ wait: 3100 });
    p.request(5)();
    assert.equal(p.calls[5], stem + "5&height=720");
    const complete = p.request(6);
    p.video.dispatchEvent(new Event(event));
    complete();
    p.request(7)();
    assert.equal(p.calls[7], stem + "7");
  }
});

test("retry, skipped cuts, invalid samples and aborts never carry an HD request forward", () => {
  for (const sample of [{ retry: 1 }, { aborted: true }, { bytes: 0 }, { wait: NaN }, { transfer: -1 }, { transfer: 4200 }]) {
    const p = player();
    for (let n = 0; n < 4; ++n) p.request(n)();
    p.request(4)(sample);
    p.request(5)();
    assert.equal(p.calls.at(-1), stem + "5");
  }
  const p = player();
  for (let n = 0; n < 4; ++n) p.request(n)();
  p.request(8)();
  assert.equal(p.calls.at(-1), stem + "8");
  p.close();
  p.request(9);
  assert.deepEqual(p.errors, ["aborted"]);
  assert.equal(p.calls.length, 5);
});

test("only numbered cuts of this exact selection can reach the loader", () => {
  const p = player();
  for (const url of [stem + "main", stem + "2", stem + "01", stem + "1&height=720",
    stem.replace("trial.invalid", "outside.invalid") + "1", stem.replace("grab.a", "grab.b") + "1"]) {
    p.request(1, url);
  }
  p.request(3600);
  assert.deepEqual(p.calls, []);
  assert.deepEqual(p.errors, Array(7).fill(400));
});

test("tiny responses and canceled in-flight readings do not authorize an increase", () => {
  const p = player();
  for (let n = 0; n < 5; ++n) p.request(n)({ bytes: 12_000, transfer: 1 });
  const stale = p.request(5);
  const fresh = p.request(6);
  fresh();
  stale();
  p.request(7)();
  assert.deepEqual(p.calls, Array.from({ length: 8 }, (_, n) => stem + n));
  p.request(8)();
  assert.equal(p.calls[8], stem + "8&height=720");
});

test("the same cut retried after a failure starts at 360 and waits before climbing again", () => {
  const p = player();
  for (let n = 0; n < 4; ++n) p.request(n)();
  p.request(4);
  for (let n = 4; n < 9; ++n) p.request(n)();
  assert.equal(p.calls[4], stem + "4&height=1080");
  assert.deepEqual(p.calls.slice(5, 9), [4, 5, 6, 7].map(n => stem + n));
  assert.equal(p.calls[9], stem + "8&height=720");
});
