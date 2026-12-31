import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

function source(path) {
  return readFileSync(new URL("../../src/web/" + path, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "");
}
const player = source("player-choice.js") + "\n" + source("player.js").replace("import(HLS_MODULE)", "moduleStub");
const settle = () => new Promise((resolve) => setImmediate(resolve));

function setup(answer) {
  const requests = [], events = [], instances = [];
  class Hls {
    static Events = { ERROR: "error", FRAG_LOADED: "loaded" };
    static isSupported() { return true; }
    constructor(options) { this.at = options.startPosition; instances.push(this); }
    on(name, callback) { this[name] = callback; }
    fail(code, fatal = true, details = "fragLoadError", sn = 7) {
      this.error(null, { details, fatal, response: { code, url: "private" }, frag: { sn, url: "private" } });
    }
    destroy() { this.destroyed = true; }
    loadSource(url) { this.url = url; }
    attachMedia() {}
  }
  const { load, unstick } = runInNewContext(player + "\n({ load, unstick })", {
    window: { MediaSource: { isTypeSupported: () => true } },
    document: { createElement: () => ({ canPlayType: () => "" }) },
    moduleStub: { default: Hls },
    drawStyled() {}, h() {},
    conversionCodec: () => ({ codec: "h264", why: null }),
    api: async (path, { method, body }) => {
      assert.equal(path, "/files/1/transcode");
      assert.equal(method, "POST");
      requests.push({ ...body });
      await answer?.(requests.length);
      return { playlist_url: "private-" + requests.length };
    },
  });
  const s = {
    fileId: 1, loads: 0, choice: { audio: 1, quality: 10000000 }, textTracks: [],
    info: { media: { container: "mpegts", bit_rate: 5000000, video: [{ codec: "hevc" }], audio: [{ index: 1, codec: "aac" }] } },
    ctx: { current: () => true }, log: { note: (...args) => events.push(args) },
    status: { append() {} }, video: { plays: 0, paused: false, async play() { this.plays++; }, removeAttribute() {}, textTracks: [] },
  };
  return { s, load: () => load(s, 12), stuck: () => unstick(s), requests, events, instances };
}

test("a refused transport copy asks for a fresh conversion at the requested start", async () => {
  const p = setup((n) => { if (n === 1) throw { status: 422 }; });
  await p.load();
  assert.deepEqual(p.requests, [{ video_codec: "copy", audio_stream: 1 }, { video_codec: "h264", audio_stream: 1 }]);
  assert.equal(p.instances[0].at, 12);
  assert.equal(p.instances[0].url, "private-2");
  assert.doesNotMatch(JSON.stringify(p.events), /private/);
});

test("a later burst keeps the playhead and pause state and cannot trigger a loop", async () => {
  for (const [code, time, paused] of [[502, 18.125, false], [422, 0, true]]) {
    const p = setup();
    await p.load();
    const old = p.instances[0];
    Object.assign(p.s.video, { currentTime: time, readyState: 2, paused });
    old.fail(code, false);
    assert.equal(p.requests.length, 1);
    old.fail(code);
    await settle();
    assert.equal(old.destroyed, true);
    assert.equal(p.instances[1].at, time);
    assert.equal(p.instances[1].url, "private-2");
    assert.equal(p.s.video.plays, paused ? 1 : 2);
    old.fail(502);
    p.instances[1].fail(502);
    await settle();
    assert.equal(p.requests.length, 2);
    assert.equal(p.requests[1].video_codec, "h264");
    assert.equal(p.events.filter(([key]) => key === "conversion_error").length, 3);
    assert.doesNotMatch(JSON.stringify(p.events), /private/);
  }
});

test("an unavailable playlist before metadata keeps the requested position", async () => {
  const p = setup();
  await p.load();
  p.instances[0].fail(422, true, "manifestLoadError");
  await settle();
  assert.equal(p.instances[1].at, 12);
});

test("authorization, other containers and stale requests cannot start a conversion", async () => {
  for (const status of [401, 403, 404, 429, 500, 503]) {
    const p = setup(() => { throw { status }; });
    await assert.rejects(p.load(), { status });
    assert.equal(p.requests.length, 1);
    const q = setup();
    await q.load();
    q.instances[0].fail(status);
    assert.equal(q.requests.length, 1);
  }
  const p = setup();
  p.s.info.media.container = "matroska";
  await p.load();
  p.instances[0].fail(502);
  assert.equal(p.requests.length, 1);
  const q = setup();
  await q.load();
  q.s.ctx.current = () => false;
  q.instances[0].fail(502);
  assert.equal(q.requests.length, 1);
  const late = setup(() => { late.s.loads++; throw { status: 422 }; });
  await late.load();
  assert.equal(late.requests.length, 1);
});

test("a paused seek without metadata keeps the target, tracks and paused state", async () => {
  const p = setup();
  p.s.choice.subtitle = 2;
  p.s.textTracks = [{ track: 2 }];
  p.s.video.textTracks = [{ mode: "disabled" }];
  await p.load();
  const first = p.instances[0];
  Object.assign(p.s.video, { readyState: 0, currentTime: 19.625, paused: true });
  p.s.video.textTracks[0].mode = "disabled";
  first.fail(502);
  await settle();
  first.loaded(null, {});
  first.fail(422);
  assert.equal(p.instances[1].at, 19.625);
  assert.equal(p.s.video.plays, 1);
  assert.equal(p.s.video.textTracks[0].mode, "showing");
  assert.deepEqual(p.requests[1], { video_codec: "h264", audio_stream: 1 });
  assert.equal(p.requests.length, 2);
});

test("a stuck seek into a refused part converts at once and stays paused", async () => {
  const p = setup();
  await p.load();
  Object.assign(p.s.video, { readyState: 1, currentTime: 100, paused: true });
  p.instances[0].fail(502, false);
  p.stuck();
  await settle();
  assert.deepEqual(p.requests.map((r) => r.video_codec), ["copy", "h264"]);
  assert.equal(p.instances[1].at, 100);
  assert.equal(p.s.video.plays, 1);
});

test("a stuck seek the server didn't refuse, or no longer refuses, loads the copy again", async () => {
  for (const recovered of [false, true]) {
    const p = setup();
    p.s.auto = { heard() {} };
    await p.load();
    Object.assign(p.s.video, { readyState: 1, currentTime: 100 });
    if (recovered) {
      p.instances[0].fail(502, false);
      p.instances[0].loaded(null, {});
    } else {
      p.instances[0].fail(503, false);
    }
    p.stuck();
    await settle();
    assert.deepEqual(p.requests.map((r) => r.video_codec), ["copy", "copy"]);
  }
});

test("three refusals of the same fragment convert once before hls.js gives up", async () => {
  for (const code of [422, 502]) {
    const p = setup();
    await p.load();
    const hls = p.instances[0];
    hls.fail(code, false);
    hls.fail(code, false);
    assert.equal(p.requests.length, 1);
    Object.assign(p.s.video, { readyState: 3, currentTime: 5.25, paused: true });
    hls.fail(code, false);
    await settle();
    hls.fail(code, true);
    assert.deepEqual(p.requests.map((r) => r.video_codec), ["copy", "h264"]);
    assert.equal(p.instances[1].at, 5.25);
    assert.equal(p.s.video.plays, 1);
    assert.doesNotMatch(JSON.stringify([p.s.refused, p.events]), /private/);
  }
});

test("the count belongs to one part of one load and a successful read clears it", async () => {
  const p = setup();
  p.s.auto = { heard() {} };
  await p.load();
  const hls = p.instances[0];
  for (const sn of [7, 7, 8, 8]) hls.fail(502, false, "fragLoadError", sn);
  hls.loaded(null, {});
  hls.fail(502, false, "fragLoadError", 8);
  for (let i = 0; i < 3; i++) hls.fail(502, false, "fragLoadError", "private");
  assert.equal(p.requests.length, 1);
  assert.doesNotMatch(JSON.stringify(p.s.refused), /private/);
  p.s.mode = null;
  await p.load();
  hls.fail(502, false);
  p.instances[1].fail(502, false);
  assert.deepEqual(p.requests.map((r) => r.video_codec), ["copy", "copy"]);
});

test("a later denial cancels earlier refusals even when a seek gets stuck", async () => {
  for (const code of [401, 403, 404, 429, 500, 503]) {
    const p = setup();
    await p.load();
    const hls = p.instances[0];
    hls.fail(502, false);
    hls.fail(502, false);
    hls.fail(code, false);
    p.stuck();
    await settle();
    assert.deepEqual(p.requests.map((r) => r.video_codec), ["copy", "copy"]);
  }
});

test("demux errors and failures outside a transport copy do not change rendition", async () => {
  for (const detail of ["fragParsingError", "bufferAppendError", "fragLoadTimeOut"]) {
    const p = setup();
    await p.load();
    for (let i = 0; i < 3; i++) p.instances[0].fail(502, false, detail);
    assert.equal(p.s.refused, null);
    assert.equal(p.requests.length, 1);
  }
  const p = setup();
  p.s.info.media.container = "matroska";
  await p.load();
  for (let i = 0; i < 3; i++) p.instances[0].fail(502, false);
  assert.equal(p.requests.length, 1);
});

test("an interlaced film the browser could play is converted, so moving edges aren't combed", async () => {
  const { load, s, requests } = setup();
  s.info.media.video = [{ codec: "h264", interlaced: true }];
  s.info.media.container = "matroska";
  await load();
  assert.equal(requests[0].video_codec, "h264");
  const whole = setup();
  whole.s.info.media.video = [{ codec: "h264", interlaced: false }];
  whole.s.info.media.container = "matroska";
  await whole.load();
  assert.equal(whole.requests[0].video_codec, "copy");
});
