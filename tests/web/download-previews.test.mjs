import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

// Drive the actual page and playback controller with an isolated clock and network.
const source = ["watch-only", "preview-readiness", "preview-index", "preview-buffer", "wanted-downloads"].map(name =>
  readFileSync(new URL(`../../src/web/${name}.js`, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "")).join("\n");
class SignedOut extends Error {}
const row = { id: 22, preview: true };
const item = { id: "grab." + "b".repeat(32), title: "a <clip>.mp4" };

function page(reply = () => new Response(null), Hls) {
  const calls = [];
  const events = [];
  function h(tag, props, ...children) {
    return Object.assign(new EventTarget(), {
      tag, ...props, children, paused: true, currentTime: 0, playbackRate: 1, readyState: 0, buffered: { length: 0 },
      replaceChildren(...nodes) { this.children = nodes; },
      append(...nodes) { this.children.push(...nodes); },
      fire(name) { this.dispatchEvent(new Event(name)); },
      focus() {},
      canPlayType() { return Hls ? "" : "maybe"; },
      async play() { this.paused = false; events.push("play"); this.fire("play"); },
      pause() { this.paused = true; events.push("pause"); this.fire("pause"); },
      removeAttribute(key) { delete this[key]; },
      load() { events.push("load"); this.error = null; this.currentTime = this.readyState = 0; },
      advance(time) { this.readyState = 4; this.currentTime = time; this.fire("timeupdate"); },
      fail(code = 2) { this.error = { code }; this.pause(); this.fire("error"); },
    });
  }
  function api(path, options) {
    return new Promise((resolve, reject) => calls.push({ path, ...options, resolve, reject }));
  }
  let leave;
  const timers = new Map(), network = new EventTarget(), checks = [], sources = [];
  let next = 0, now = 0;
  const controller = Hls ? source.replace("import(HLS_MODULE)", "moduleStub") : source;
  const render = runInNewContext(controller + "\npreviewPanel", {
    api, SignedOut, h, AbortController, clock: String, mse: null, moduleStub: Promise.resolve({ default: Hls }),
    document: { activeElement: null }, performance: { now: () => now },
    EventSource: class {
      constructor() { sources.push(this); }
      close() {}
      send(data) { this.onmessage({ data }); }
    },
    addEventListener: network.addEventListener.bind(network),
    announce(text) { events.push(text); },
    fetch(url, opts) { checks.push([url, opts]); return reply(url, opts); },
    setTimeout(fn, ms) { timers.set(++next, { fn, ms }); return next; },
    clearTimeout(id) { timers.delete(id); },
  });
  async function fireAfter(ms) {
    const task = [...timers].find(([, task]) => task.ms === ms);
    assert.ok(task, `expected timer at ${ms} ms, got ${JSON.stringify([...timers])}`);
    timers.delete(task[0]);
    task[1].fn();
    await tick();
  }
  const preview = render({
    current: () => true,
    signedOut: () => events.push("signedOut"),
    onLeave: (fn) => { leave = fn; },
  });
  return { ...preview, leave, calls, events, checks, sources, timers, fireAfter, elapsed(ms) { now += ms; }, online: () => network.dispatchEvent(new Event("online")) };
}

test("a refresh never starts a preview and a file needs an explicit choice", async () => {
  const p = page();
  p.refresh([row]);
  assert.equal(p.calls.length, 0);
  const opened = p.open(row);
  assert.equal(p.calls[0].path, "/downloads/22/preview");
  assert.equal(p.calls[0].method, "POST");
  p.calls[0].resolve({ items: [item, { ...item, id: "../private" }] });
  await opened;
  assert.deepEqual(p.events, []);
  const choices = p.panel.children.at(-1).children;
  assert.equal(choices.length, 1);
  assert.equal(choices[0].children[0], item.title);
  choices[0].onclick();
  const video = p.panel.children.at(-1);
  assert.equal(video.src, "/api/v1/watch/" + item.id);
  p.refresh([row]);
  assert.deepEqual(p.events, ["play"]);
  p.refresh([{ ...row, preview: false }]);
  assert.deepEqual(p.events, ["play", "pause", "load"]);
  assert.equal(video.src, undefined);
  assert.equal(p.panel.hidden, true);
});

test("watch-only files open paused and survive managed Queue refreshes until revoked", async () => {
  const p = page();
  const session = { id: "a".repeat(32) };
  const opened = p.openStream(session);
  assert.equal(p.calls[0].path, "/streams/" + session.id);
  assert.equal(p.calls[0].method, undefined);
  p.calls[0].resolve({ items: [item] });
  await opened;
  p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  p.refresh([]);
  p.refreshStreams([session]);
  p.endStream("c".repeat(32));
  assert.equal(video.src, "/api/v1/watch/" + item.id);
  assert.deepEqual(p.events, []);
  p.endStream(session.id);
  assert.equal(video.src, undefined);
  assert.deepEqual(p.events, ["pause", "load"]);
  const pending = p.openStream(session);
  p.refreshStreams([]);
  assert.ok(p.calls[1].signal.aborted);
  p.calls[1].resolve({ items: [item] });
  await pending;
  assert.equal(p.panel.hidden, true);
});

test("an empty stream retries just the file list and leaves video choice to the viewer", async () => {
  const p = page();
  const session = { id: "e".repeat(32) };
  const opened = p.openStream(session);
  p.calls[0].resolve({ items: [] });
  await tick();
  assert.match(p.panel.children[1].textContent, /Deluge/);
  await p.fireAfter(2000);
  p.calls[1].resolve({ items: [] });
  await tick();
  await p.fireAfter(4000);
  p.calls[2].resolve({ items: [item] });
  await opened;
  assert.equal(p.panel.children.at(-1).children[0].children[0], item.title);
  assert.equal(p.timers.size, 0);
  assert.equal(p.calls.length, 3);
  for (const call of p.calls) {
    assert.equal(call.path, "/streams/" + session.id);
    assert.equal(call.method, undefined);
  }
  assert.deepEqual(p.events, []);
});

test("listing a new stream has a fixed budget and never repeats a denied request", async () => {
  for (const denied of [true, false]) {
    const p = page();
    const opened = p.openStream({ id: "e".repeat(32) });
    p.calls[0].resolve({ items: [] });
    await tick();
    for (const delay of [2000, 4000, 8000]) {
      await p.fireAfter(delay);
      if (denied) {
        p.calls.at(-1).reject(Object.assign(new Error("private"), { status: 403 }));
        break;
      }
      p.calls.at(-1).resolve({ items: [] });
      await tick();
    }
    await opened;
    assert.equal(p.calls.length, denied ? 2 : 4);
    assert.equal(p.timers.size, 0);
    assert.doesNotMatch(p.panel.children[1].textContent, /private/);
    assert.equal(p.panel.children.at(-1).children.length, 0);
  }
});

test("closing a waiting stream cancels the timer or the in-flight list", async () => {
  for (const inFlight of [true, false]) {
    const p = page();
    const opened = p.openStream({ id: "e".repeat(32) });
    p.calls[0].resolve({ items: [] });
    await tick();
    assert.equal(p.timers.size, 1);
    if (inFlight) await p.fireAfter(2000);
    p.leave();
    assert.ok(p.calls.at(-1).signal.aborted);
    if (inFlight) p.calls.at(-1).resolve({ items: [item] });
    await opened;
    assert.equal(p.timers.size, 0);
    assert.equal(p.panel.hidden, true);
    assert.equal(p.panel.children.length, 0);
  }
});

test("another choice, closing and navigating away cancel pending lookups", async () => {
  const p = page();
  const one = p.open(row);
  const two = p.open({ ...row, id: 23 });
  assert.equal(p.calls[0].signal.aborted, true);
  p.calls[0].resolve({ items: [item] });
  await one;
  assert.equal(p.panel.children[2].children.length, 0);
  p.panel.children[0].onclick();
  assert.equal(p.calls[1].signal.aborted, true);
  p.calls[1].resolve({ items: [item] });
  await two;
  const three = p.open(row);
  p.leave();
  assert.equal(p.calls[2].signal.aborted, true);
  p.calls[2].resolve({ items: [item] });
  await three;
  assert.equal(p.panel.children.length, 0);
  assert.deepEqual(p.events, []);
});

test("errors stay generic and an expired login closes the preview", async () => {
  const p = page();
  const one = p.open(row);
  p.calls[0].reject(new Error("sensitive details"));
  await one;
  assert.doesNotMatch(p.panel.children[1].textContent, /sensitive/);
  const two = p.open(row);
  p.calls[1].reject(new SignedOut());
  await two;
  assert.deepEqual(p.events, ["signedOut"]);
  assert.equal(p.panel.hidden, true);
});

const tick = () => new Promise(resolve => setImmediate(resolve));
async function playing(reply, source, mime) {
  const p = page(reply);
  const opened = source === "stream" ? p.openStream(row) : p.open(source ? { ...row, state: source } : row);
  p.calls[0].resolve({ items: [{ ...item, mime }] });
  await opened;
  p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  const [ahead, notice, stay, stop, retry] = p.panel.children.at(-2).children;
  return { ...p, video, ahead, notice, stay, stop, retry };
}

test("only the continuous reserve counts, and the viewer can stay paused after a stall", async () => {
  for (const done of ["stay", "refill", "timer"]) {
    const { video, ahead, notice, stay, fireAfter, checks, events } = await playing();
    let edge = 8;
    video.buffered = { length: 2, start: i => i ? 15 : 0, end: i => i ? 42 : edge };
    video.advance(5.1);
    assert.match(ahead.textContent, /2 s/);
    video.advance(8);
    video.readyState = 2;
    video.fire("waiting");
    assert.equal(video.paused, true);
    assert.equal(video.preload, "auto");
    assert.match(notice.textContent, /Refilling to 5 s/);
    if (done === "stay") stay.fire("click");
    if (done === "timer") await fireAfter(6000);
    edge = 13;
    video.fire("progress");
    assert.equal(video.paused, done === "stay");
    assert.equal(video.preload, "none");
    assert.equal(events.filter(e => e === "play").length, done === "stay" ? 1 : 2);
    assert.equal(checks.length, 0);
  }
});

async function repeatStall() {
  const p = await playing(undefined, "stream");
  const { video } = p;
  await video.play();
  let edge = 8;
  video.buffered = { length: 2, start: i => i ? 30 : 0, end: i => i ? 60 : edge };
  function stall(at) {
    video.advance(at - 3);
    video.advance(at);
    video.readyState = 2;
    video.fire("waiting");
    assert.equal(video.paused, true);
  }
  function grow(to) {
    edge = to;
    video.fire("progress");
  }
  stall(8);
  p.elapsed(6000);
  grow(11);
  await p.fireAfter(6000);
  assert.equal(video.paused, false);
  stall(11);
  return { ...p, grow };
}

test("only recent playable growth extends a repeat refill, for at most twelve seconds", async () => {
  const { video, grow, elapsed, fireAfter, checks, timers } = await repeatStall();
  elapsed(5500);
  grow(13);
  elapsed(500);
  await fireAfter(6000);
  assert.equal(video.paused, true);
  for (const [interval, edge] of [[1500, 13.5], [2000, 14], [2000, 15]]) {
    elapsed(interval);
    grow(edge);
    await fireAfter(interval);
    assert.equal(video.paused, true);
  }
  elapsed(500);
  await fireAfter(500);
  assert.equal(video.paused, false);
  assert.equal(video.preload, "none");
  assert.equal(checks.length, 0);
  assert.deepEqual([...timers.values()].map(t => t.ms), [32000]);
});

test("two fast advances can resume a repeat refill with three seconds at the chosen speed", async () => {
  for (const speed of [1, 2]) {
    const { video, elapsed, grow, checks } = await repeatStall();
    video.playbackRate = speed;
    video.fire("ratechange");
    elapsed(1000);
    grow(11 + 2 * speed);
    elapsed(500);
    grow(11 + 3 * speed);
    assert.equal(video.paused, true);
    elapsed(500);
    grow(11 + 4 * speed);
    assert.equal(video.paused, false);
    assert.equal(checks.length, 0);
  }
});

test("a later buffered range or stale progress cannot prolong a repeat refill", async () => {
  const { video, elapsed, fireAfter, grow } = await repeatStall();
  grow(13);
  elapsed(6000);
  video.fire("progress");
  await fireAfter(6000);
  assert.equal(video.paused, false);
});

test("growth that stops releases the player after two seconds without restarting the stall timer", async () => {
  const { video, elapsed, fireAfter, grow, timers } = await repeatStall();
  const watchdog = [...timers.values()].find(t => t.ms === 32000);
  assert.ok(watchdog);
  elapsed(6000);
  grow(13);
  await fireAfter(6000);
  assert.equal(video.paused, true);
  elapsed(2000);
  grow(13.1);
  await fireAfter(2000);
  assert.equal(video.paused, false);
  assert.deepEqual([...timers.values()], [watchdog]);
});

test("a longer refill yields to a full buffer, a seek, Play, Stay paused or closing", async () => {
  for (const action of ["full", "seek", "play", "stay", "close"]) {
    const { video, elapsed, grow, stay, leave, fireAfter, timers, checks } = await repeatStall();
    elapsed(6000);
    grow(14);
    await fireAfter(6000);
    assert.equal(video.paused, true);
    if (action === "play") await video.play();
    if (action === "seek") video.fire("seeking");
    if (action === "stay") stay.fire("click");
    if (action === "close") leave();
    grow(21);
    assert.equal(video.paused, action === "stay" || action === "close");
    assert.equal(video.preload, "none");
    assert.equal([...timers.values()].some(t => t.ms === 2000), false);
    assert.equal(checks.length, 0);
  }
});

test("a startup failure asks for one byte with bounded backoff and a manual retry", async () => {
  const { video, checks, timers, fireAfter, retry, notice } = await playing(() => new Response("private path", { status: 503 }));
  video.fail(4);
  for (const delay of [2000, 4000, 8000]) await fireAfter(delay);
  assert.equal(timers.size, 0);
  assert.equal(checks.length, 3);
  for (const [url, opts] of checks) {
    assert.equal(url, "/api/v1/watch/" + item.id);
    assert.equal(opts.method, "GET");
    assert.equal(opts.headers.Range, "bytes=0-0");
    assert.equal(opts.cache, "no-store");
    assert.equal(opts.redirect, "error");
  }
  assert.doesNotMatch(notice.textContent, /private path/);
  assert.equal(retry.hidden, false);
  retry.fire("click");
  video.fail(3);
  assert.equal(timers.size, 0);
  assert.equal(retry.hidden, false);
});

test("a readable first byte can precede the rest of the opening pieces", async () => {
  for (const source of ["stream", "downloading"]) {
    const p = await playing((_, opts) => new Response(null, { status: opts.method === "HEAD" ? 200 : 206 }), source);
    await p.video.play();
    for (const ms of [2000, 4000, 8000]) {
      p.video.fail(4);
      await p.fireAfter(ms);
    }
    assert.deepEqual(p.checks.map(([, opts]) => opts.method), ["GET", "HEAD", "HEAD"]);
    assert.equal(p.checks[0][1].headers.Range, "bytes=0-0");
    assert.equal(p.events.filter(e => e === "load").length, 3);
    p.video.fail(4);
    assert.equal(p.timers.size, 0);
    assert.equal(p.retry.hidden, false);
  }
});

test("an opening retry respects revocation, dismissal and completed files", async () => {
  for (const action of ["revoked", "closed", "completed"]) {
    const p = await playing((_, opts) => new Response(null, { status: opts.method === "HEAD" ? 401 : 206 }),
      action === "completed" ? "completed" : "stream");
    if (p.video.paused) await p.video.play();
    p.video.fail(4);
    await p.fireAfter(2000);
    p.video.fail(4);
    if (action === "closed") p.leave();
    if (action === "revoked") {
      await p.fireAfter(4000);
      assert.ok(p.events.includes("signedOut"));
    } else {
      assert.equal(p.checks.length, 1);
    }
    if (action === "completed") assert.equal(p.retry.hidden, false);
    assert.equal(p.timers.size, 0);
  }
});

function opening({ end = 4096, size = end + 512, type = "mdat", headers } = {}) {
  const prefix = Buffer.alloc(256);
  prefix.writeUInt32BE(16);
  prefix.write("ftypisom", 4);
  prefix.writeUInt32BE(8, 16);
  prefix.write("free", 20);
  prefix.write(type, 28);
  if (end > 0xffffffff) {
    prefix.writeUInt32BE(1, 24);
    prefix.writeBigUInt64BE(BigInt(end) - 24n, 32);
  } else prefix.writeUInt32BE(end - 24, 24);
  return new Response(prefix, { status: 206, headers: {
    "Content-Type": "video/mp4", "Content-Length": "256", "Content-Range": `bytes 0-255/${size}`, ...headers,
  } });
}

function pendingIndex() {
  return new Response(null, { status: 503, headers: { "Retry-After": "2" } });
}

test("an MP4 waiting on its index checks just that box before the next reload", async () => {
  for (const source of ["stream", "downloading"]) {
    const end = 80 * 1024 ** 3;
    let calls = 0;
    const p = await playing(() => {
      if (++calls === 1) return opening({ end });
      return calls === 5 ? new Response(null, { status: 206 }) : pendingIndex();
    }, source, "video/mp4");
    await p.video.play();
    p.video.fail(source === "stream" ? 4 : 2);
    for (const delay of [2000, 4000, 8000]) {
      await p.fireAfter(delay);
      assert.equal(p.events.includes("load"), false);
      assert.match(p.notice.textContent, /Waiting for MP4 metadata/);
    }
    await p.fireAfter(16000);
    assert.equal(p.events.filter(event => event === "load").length, 1);
    assert.equal(p.checks.length, 5);
    for (const [i, [url, opts]] of p.checks.entries()) {
      assert.equal(url, "/api/v1/watch/" + item.id);
      assert.equal(opts.method, "GET");
      assert.equal(opts.headers.Range, i ? `bytes=${end}-${end + 7}` : "bytes=0-255");
      assert.equal(opts.cache, "no-store");
      assert.equal(opts.credentials, "same-origin");
      assert.equal(opts.mode, "same-origin");
      assert.equal(opts.redirect, "error");
    }
  }
});

test("a tail probe cannot follow a refusal or restart a closed preview", async () => {
  for (const action of [401, 403, 404, "close", "stop", "seek"]) {
    let finish;
    const p = await playing((_, opts) => opts.headers.Range === "bytes=0-255" ? opening()
      : new Promise(resolve => { finish = resolve; }), "downloading", "video/mp4");
    await p.video.play();
    p.video.fail(4);
    await p.fireAfter(2000);
    assert.equal(p.checks.length, 2);
    if (typeof action === "number") finish(new Response("private", { status: action }));
    else {
      if (action === "stop") p.stop.fire("click");
      if (action === "close") p.leave();
      if (action === "seek") p.video.fire("seeking");
      assert.equal(p.checks[1][1].signal.aborted, true);
      finish(new Response(null, { status: 206 }));
    }
    await tick();
    if (typeof action === "number") {
      assert.equal(p.panel.hidden, true);
      assert.equal(p.events.includes("signedOut"), action === 401);
    }
    assert.doesNotMatch(p.notice.textContent, /private/);
    assert.equal(p.events.at(-1) === "play", false);
    if (action !== "seek") assert.equal(p.timers.size, 0);
  }
});

test("only a pending index extends startup checks and the extension is bounded", async () => {
  for (const reason of ["pending", "busy", "backoff"]) {
    const p = await playing((_, opts) => opts.headers.Range === "bytes=0-255" ? opening()
      : reason === "pending" ? pendingIndex()
      : new Response(null, { status: 503, headers: { "Retry-After": reason === "busy" ? "3" : "61" } }),
    "downloading", "video/mp4");
    await p.video.play();
    p.video.fail(4);
    const timers = reason === "pending" ? [2000, 4000, 8000, 16000, 30000, 45000]
      : reason === "busy" ? [2000, 4000, 8000] : [2000];
    for (const delay of timers) await p.fireAfter(delay);
    assert.equal(p.timers.size, 0);
    assert.equal(p.retry.hidden, false);
    assert.equal(p.events.includes("load"), false);
    if (reason === "pending") {
      assert.equal(p.checks.length, 7);
      assert.ok(p.checks.slice(1).every(([, opts]) => opts.headers.Range === "bytes=4096-4103"));
    }
  }
});

test("skip MP4 predictions for unknown layouts, untrusted headers and completed previews", async () => {
  for (const opts of [{ type: "moov" }, { type: "moof" }, { end: 26 }, { size: 4000 },
    { size: 4103 }, { size: 8192 }, { size: 1e9 }, { size: 1e16 },
    { headers: { "Content-Range": "bytes 1-256/4224" } }, { headers: { "Content-Length": "257" } },
    { headers: { "Content-Type": "text/plain" } }, { headers: { "Content-Encoding": "gzip" } }]) {
    const p = await playing(() => opening(opts), "downloading", "video/mp4");
    await p.video.play();
    p.video.fail(4);
    await p.fireAfter(2000);
    assert.equal(p.checks.length, 1);
    assert.equal(p.events.includes("load"), true);
  }
  for (const [state, mime] of [["completed", "video/mp4"], ["downloading", "video/webm"]]) {
    const p = await playing(() => opening(), state, mime);
    await p.video.play();
    p.video.fail(4);
    await p.fireAfter(2000);
    assert.equal(p.checks.length, 1);
    assert.equal(p.checks[0][1].headers.Range, "bytes=0-0");
  }
});

test("a stopped MP4 opening check cannot request the predicted offset", async () => {
  let resolve;
  const p = await playing(() => new Promise(done => { resolve = done; }), "stream", "video/mp4");
  await p.video.play();
  p.video.fail(4);
  await p.fireAfter(2000);
  assert.equal(p.checks[0][1].headers.Range, "bytes=0-255");
  p.stop.fire("click");
  resolve(opening());
  await tick();
  assert.equal(p.checks.length, 1);
  assert.equal(p.timers.size, 0);
  assert.equal(p.events.includes("load"), false);
});

test("a slow MP4 prefix uses the regular startup budget and skips inspection after playback", async () => {
  let first = true;
  const p = await playing(() => {
    if (!first) return opening();
    first = false;
    return pendingIndex();
  }, "downloading", "video/mp4");
  await p.video.play();
  p.video.fail(4);
  await p.fireAfter(2000);
  assert.equal(p.checks.length, 1);
  assert.match(p.notice.textContent, /Retry 2 of 3/);
  await p.fireAfter(4000);
  assert.equal(p.checks.length, 3);
  p.video.advance(1);
  p.video.fire("loadedmetadata");
  p.video.advance(5);
  p.video.advance(20);
  p.video.fail(2);
  await p.fireAfter(2000);
  assert.equal(p.checks.at(-1)[1].method, "HEAD");
});

test("a long outage resumes the seek using authenticated headers only", async () => {
  let ready = false;
  const { video, timers, checks, fireAfter, online, events, notice } = await playing(() => {
    if (!ready) throw new Error("offline");
    return new Response(null);
  });
  video.advance(52);
  video.currentTime = 85.25;
  video.fire("seeking");
  video.fail();
  for (const ms of [2000, 4000, 8000]) await fireAfter(ms);
  assert.match(notice.textContent, /No reply from the server.*Retry 4 of 6/);
  online();
  await tick();
  online();
  await tick();
  assert.equal(checks.length, 4);
  await fireAfter(30000);
  ready = true;
  await fireAfter(45000);
  assert.equal(checks.length, 6);
  for (const [url, options] of checks) {
    assert.equal(url, "/api/v1/watch/" + item.id);
    assert.equal(options.method, "HEAD");
    assert.equal(options.credentials, "same-origin");
    assert.equal(options.mode, "same-origin");
    assert.equal(options.redirect, "error");
    assert.equal(options.cache, "no-store");
    assert.equal(options.body, undefined);
  }
  video.fire("loadedmetadata");
  assert.equal(video.currentTime, 85.25);
  assert.equal(events.filter(e => e === "load").length, 1);
  video.fire("playing");
  assert.equal(timers.size, 0);
  video.advance(96);
  video.fail();
  await fireAfter(2000);
  assert.equal(checks.length, 7);
});

test("revoked access closes the player without exposing a server response", async () => {
  for (const status of [401, 403, 404, 409, 410]) {
    const { video, panel, events, timers, fireAfter } = await playing(() => new Response("secret", { status }));
    video.fail();
    await fireAfter(2000);
    assert.equal(video.src, undefined);
    assert.equal(panel.hidden, true);
    assert.equal(events.at(-1), status === 401 ? "signedOut" : "This preview is no longer available.");
    assert.equal(timers.size, 0);
  }
});

test("a pending check cannot restart after leaving, stopping, a seek, pause or a changed download", async () => {
  for (const action of ["leave", "pause", "stop", "seek", "refresh"]) {
    let resolve;
    const p = await playing(() => new Promise(done => { resolve = done; }));
    p.video.fire("waiting");
    await p.fireAfter(32000);
    await p.fireAfter(2000);
    if (action === "leave") p.leave();
    if (action === "stop") p.stop.fire("click");
    if (action === "pause") p.video.pause();
    if (action === "seek") p.video.fire("seeking");
    if (action === "refresh") p.refresh([]);
    assert.ok(p.checks[0][1].signal.aborted);
    resolve(new Response(null));
    await tick();
    assert.equal(p.events.filter(e => e === "play").length, 1);
    if (action !== "seek") assert.equal(p.timers.size, 0);
  }
});

test("a server delay is respected even after reconnect, and waits over a minute stay manual", async () => {
  for (const delay of [20, 61]) {
    const { video, online, checks, timers, retry, fireAfter } = await playing(() =>
      new Response(null, { status: 429, headers: { "Retry-After": String(delay) } }));
    video.advance(6);
    video.fail();
    await fireAfter(2000);
    online();
    assert.equal(checks.length, 1);
    if (delay === 20) await fireAfter(20000);
    else {
      assert.equal(timers.size, 0);
      assert.equal(retry.hidden, false);
    }
  }
});

async function prepared() {
  const p = page();
  const opened = p.open(row);
  p.calls[0].resolve({ items: [item] });
  await opened;
  const box = p.panel.children[2].children[0];
  assert.equal(box.type, "checkbox");
  assert.ok(!box.checked);
  box.checked = true;
  p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  video.duration = 900;
  const [check, build, stop, message] = p.panel.children.at(-3).children;
  function buffer(seconds, state = 3) {
    video.readyState = state;
    const edge = video.currentTime + seconds;
    video.buffered = { length: 2, start: i => i ? edge + 1 : 0, end: i => i ? edge + 100 : edge };
    video.fire("progress");
  }
  return { ...p, video, check, build, stop, message, buffer };
}

test("opening paused waits for a click, counts only continuous video and leaves playback paused", async () => {
  const { video, check, stop, message, buffer, events, elapsed, timers, checks } = await prepared();
  assert.equal(video.paused, true);
  assert.equal(video.preload, "none");
  assert.equal(timers.size, 0);
  check.fire("click");
  assert.equal(video.preload, "auto");
  assert.equal(stop.hidden, false);
  buffer(4);
  elapsed(1500);
  buffer(7);
  elapsed(1500);
  buffer(10);
  assert.match(message.textContent, /Ready to try/);
  assert.equal(video.preload, "none");
  assert.equal(video.paused, true);
  assert.deepEqual(events, []);
  assert.equal(timers.size, 0);
  assert.equal(checks.length, 0);
});

test("a paused startup check reports the playable reserve when the browser suspends loading", async () => {
  for (const action of ["build", "check"]) {
    const p = await prepared();
    p.video.playbackRate = 2;
    p[action].fire("click");
    p.video.networkState = 1;
    p.buffer(14.4);
    p.elapsed(2999);
    await p.fireAfter(1000);
    assert.equal(p.stop.hidden, false);
    p.elapsed(1);
    await p.fireAfter(1000);
    assert.match(p.message.textContent, /browser paused loading.*7 s buffered at this speed/i);
    assert.doesNotMatch(p.message.textContent, /ready/i);
    assert.equal(p.stop.hidden, true);
    assert.equal(p.video.preload, "none");
    assert.equal(p.video.paused, true);
    assert.equal(p.timers.size, 0);
    assert.equal(p.checks.length, 0);
    assert.deepEqual(p.events, []);
  }
});

test("loading, a changing reserve or unplayable video reset the idle interval", async () => {
  const p = await prepared();
  p.build.fire("click");
  p.video.networkState = 1;
  p.buffer(7);
  for (const [network, seconds, ready] of [[1, 8, 3], [2, 8, 3], [1, 8, 3], [1, 8, 2],
    [1, 8, 3], [1, 0, 3], [1, 4, 3]]) {
    p.elapsed(4000);
    p.video.networkState = network;
    p.buffer(seconds, ready);
    assert.equal(p.stop.hidden, false);
  }
  p.elapsed(3000);
  await p.fireAfter(1000);
  assert.match(p.message.textContent, /browser paused loading.*4 s buffered/i);
  p.build.fire("click");
  assert.equal(p.video.preload, "auto");
  p.elapsed(3500);
  p.buffer(24);
  assert.match(p.message.textContent, /Startup buffer ready/);
});

test("a suspended top-up does not start playback or renew the extension", async () => {
  const p = await prepared();
  p.build.fire("click");
  p.buffer(25);
  assert.equal(p.build.textContent, "Buffer to 90 s");
  p.video.networkState = 1;
  p.build.fire("click");
  p.elapsed(3000);
  await p.fireAfter(1000);
  assert.match(p.message.textContent, /browser paused loading.*25 s buffered/i);
  assert.equal(p.build.textContent, "Build startup buffer");
  assert.equal(p.video.preload, "none");
  assert.equal(p.timers.size, 0);
  assert.deepEqual(p.events, []);
});

test("a slow request gets the full check and a suspended retry keeps the raised target", async () => {
  const p = await prepared();
  p.video.networkState = 2;
  p.build.fire("click");
  p.buffer(6);
  p.elapsed(24000);
  await p.fireAfter(1000);
  assert.match(p.message.textContent, /6 of 45/);
  p.video.networkState = 1;
  p.buffer(9);
  p.elapsed(3000);
  await p.fireAfter(1000);
  assert.match(p.message.textContent, /browser paused loading.*9 s buffered/i);
  assert.equal(p.build.textContent, "Buffer to 45 s");
  assert.equal(p.timers.size, 0);
  p.buffer(8);
  assert.equal(p.build.textContent, "Build startup buffer");
  assert.equal(p.video.preload, "none");
});

test("a stalled check times out and takes a fresh click to try for the raised target", async () => {
  const { video, build, timers, events, elapsed, fireAfter, message, buffer, checks } = await prepared();
  build.fire("click");
  elapsed(5500);
  buffer(4.5);
  elapsed(2000);
  buffer(5.6);
  elapsed(52500);
  await fireAfter(1000);
  assert.match(message.textContent, /5 of 45 s buffered/);
  assert.equal(build.textContent, "Buffer to 45 s");
  assert.equal(video.preload, "none");
  assert.equal(timers.size, 0);
  build.fire("click");
  elapsed(38000);
  buffer(24);
  assert.match(message.textContent, /24 of 45 s/);
  elapsed(20000);
  buffer(45);
  assert.match(message.textContent, /Startup buffer ready.*slower than playback/);
  assert.equal(build.textContent, "Buffer to 90 s");
  assert.equal(timers.size, 0);
  assert.equal(video.preload, "none");
  build.dispatchEvent(Object.assign(new Event("click"), { detail: 2 }));
  assert.equal(timers.size, 0);
  build.fire("click");
  assert.equal(video.preload, "auto");
  elapsed(120000);
  await fireAfter(1000);
  assert.match(message.textContent, /45 of 90 s buffered/);
  assert.equal(build.textContent, "Build startup buffer");
  assert.equal(video.preload, "none");
  assert.equal(checks.length, 0);
  assert.deepEqual(events, []);
});

test("the startup reserve uses playback speed and a playable ending can finish early", async () => {
  const { video, build, buffer, timers, message } = await prepared();
  video.playbackRate = 2;
  build.fire("click");
  buffer(24);
  assert.match(message.textContent, /12 of 24 s/);
  buffer(48);
  assert.equal(build.textContent, "Buffer to 90 s");
  buffer(2);
  assert.equal(build.textContent, "Build startup buffer");
  video.duration = 10;
  build.fire("click");
  buffer(10, 2);
  assert.equal(timers.size, 1);
  buffer(10);
  assert.match(message.textContent, /Buffered to the end/);
  assert.equal(timers.size, 0);
  assert.equal(video.paused, true);
});

test("startup checks yield to playback and disappear with the source", async () => {
  for (const action of ["stop", "seek", "rate", "refresh", "leave", "play"]) {
    const p = await prepared();
    p.video.preload = "metadata";
    p.build.fire("click");
    assert.equal(p.video.preload, "auto");
    if (action === "stop") p.stop.fire("click");
    if (action === "seek") p.video.fire("seeking");
    if (action === "rate") p.video.fire("ratechange");
    if (action === "refresh") p.refresh([]);
    if (action === "leave") p.leave();
    if (action === "play") {
      await p.video.play();
      p.video.advance(5);
    }
    assert.equal(p.video.preload, "metadata", action);
    assert.equal(p.timers.size, 0, action);
    assert.equal(p.events.includes("play"), action === "play", action);
    assert.equal(p.checks.length, 0);
  }
});

test("checking readiness ends at 20 seconds without a usable reserve", async () => {
  const p = await prepared();
  p.check.fire("click");
  p.elapsed(20000);
  await p.fireAfter(1000);
  assert.equal(p.timers.size, 0);
  assert.equal(p.video.preload, "none");
  assert.match(p.message.textContent, /No playable buffer yet/);
  assert.deepEqual(p.events, []);
});

test("a single burst does not establish sustained delivery", async () => {
  const { check, buffer, elapsed, message, fireAfter, timers } = await prepared();
  check.fire("click");
  elapsed(3000);
  buffer(12);
  assert.doesNotMatch(message.textContent, /Ready to try/);
  elapsed(17000);
  await fireAfter(1000);
  assert.match(message.textContent, /Readiness uncertain/);
  assert.equal(timers.size, 0);
});

test("sustained slow delivery raises the cold target while playback remains a choice", async () => {
  const { video, build, buffer, elapsed, message, events } = await prepared();
  build.fire("click");
  buffer(1);
  for (let second = 1; second <= 46; second++) {
    elapsed(1000);
    buffer(1 + second / 2);
  }
  assert.match(message.textContent, /24 of 30 s/);
  assert.equal(video.preload, "auto");
  assert.deepEqual(events, []);
  await video.play();
  assert.equal(video.preload, "none");
  assert.equal(build.hidden, true);
});

test("a shrinking reserve warns during playback without pausing or reporting position", async () => {
  const p = await prepared();
  await p.video.play();
  p.buffer(9);
  for (let i = 1; i <= 4; ++i) {
    p.elapsed(1000);
    p.video.advance(i);
  }
  assert.match(p.message.textContent, /Buffer running low/);
  assert.deepEqual(p.events, ["play"]);
  assert.equal(p.timers.size, 0);
  assert.equal(p.checks.length, 0);
});

test("a download in progress offers a paused start and warns about missing pieces", async () => {
  const p = page();
  const pending = { ...row, state: "downloading" };
  p.refresh([pending]);
  assert.equal(p.calls.length, 0);
  const opened = p.open(pending);
  p.calls[0].resolve({ items: [item] });
  await opened;
  assert.match(p.panel.children[1].textContent, /Missing pieces/);
  assert.equal(p.panel.children[2].children[0].checked, true);
  p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  assert.equal(video.preload, "none");
  assert.equal(video.paused, true);
  assert.deepEqual(p.events, []);
  assert.equal(p.checks.length, 0);
  p.refresh([{ ...row, state: "completed" }]);
  assert.equal(p.panel.children.at(-1), video);
  assert.equal(p.calls.length, 1);
  p.refresh([{ ...pending, preview: false }]);
  assert.equal(video.src, undefined);
});

test("a viewer can choose to play a download in progress immediately", async () => {
  const p = page();
  const opened = p.open({ ...row, state: "downloading" });
  p.calls[0].resolve({ items: [item] });
  await opened;
  p.panel.children[2].children[0].checked = false;
  p.panel.children.at(-1).children[0].onclick();
  assert.deepEqual(p.events, ["play"]);
});

async function activePreview(percent, duration = 888) {
  const p = page();
  const pending = { ...row, state: "downloading", progress: percent };
  const opened = p.open(pending);
  p.calls[0].resolve({ items: [item] });
  await opened;
  p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  video.duration = duration;
  const [check, build, , message, warning] = p.panel.children.at(-3).children;
  const progress = (value, ms = 10000) => {
    p.elapsed(ms);
    p.refresh([{ ...pending, progress: value }]);
  };
  function buffer(edge) {
    video.readyState = 3;
    video.buffered = { length: 1, start: () => 0, end: () => edge };
    video.fire("progress");
  }
  return { ...p, check, build, video, progress, buffer, message, warning };
}

test("a fast local start cannot hide a slow torrent during a requested buffer check", async () => {
  const p = await activePreview(53);
  p.build.fire("click");
  p.progress(53.1);
  p.buffer(12);
  assert.equal(p.warning.hidden, true);
  p.progress(53.2);
  p.buffer(26);
  assert.match(p.warning.textContent, /torrent may take longer/);
  assert.match(p.message.textContent, /26 of 45/);
  p.buffer(46);
  assert.match(p.message.textContent, /At least 45 s.*Missing pieces/);
  assert.doesNotMatch(p.message.textContent, /Press Play/);
  assert.equal(p.video.preload, "none");
  assert.equal(p.video.paused, true);
  assert.equal(p.calls.length, 1);
  assert.equal(p.checks.length, 0);
  assert.equal(p.timers.size, 0);
  p.refresh([{ ...row, state: "completed" }]);
  assert.equal(p.warning.hidden, true);
});

test("download advice rejects stale, reset, malformed and isolated progress updates", async () => {
  for (const [last, delay] of [[12, 26000], [8, 10000], [NaN, 10000], [null, 10000], [102, 10000]]) {
    const p = await activePreview(10);
    p.progress(10.1);
    p.progress(last, delay);
    assert.equal(p.warning.hidden, true);
    assert.equal(p.video.preload, "none");
    assert.equal(p.timers.size, 0);
    assert.equal(p.calls.length, 1);
  }
  const p = await activePreview(10);
  p.progress(10.1);
  p.progress(10.2);
  assert.equal(p.warning.hidden, false);
  p.elapsed(26000);
  p.buffer(4);
  assert.equal(p.warning.hidden, true);
});

test("a stationary torrent needs 30 seconds of evidence and never restarts playback", async () => {
  const p = await activePreview(30, Infinity);
  p.progress(30);
  p.progress(30);
  assert.equal(p.warning.hidden, true);
  p.progress(30);
  assert.equal(p.warning.hidden, false);
  assert.deepEqual(p.events, []);
  assert.equal(p.video.preload, "none");
  assert.equal(p.timers.size, 0);
  p.video.duration = 50;
  p.buffer(50);
  assert.equal(p.warning.hidden, true);
});

test("the estimate accounts for speed, remaining progress and a newly selected preview", async () => {
  const p = await activePreview(50, 900);
  p.progress(50.75);
  p.progress(51.5);
  assert.equal(p.warning.hidden, true);
  p.video.playbackRate = 2;
  p.buffer(8);
  assert.equal(p.warning.hidden, false);
  p.video.playbackRate = 1;
  p.buffer(9);
  assert.equal(p.warning.hidden, true);
  p.video.currentTime = 820;
  p.buffer(829);
  assert.equal(p.warning.hidden, false);
  p.progress(99);
  assert.equal(p.warning.hidden, true);
  p.leave();
  p.refresh([{ ...row, state: "downloading", progress: 99 }]);
  assert.equal(p.video.src, undefined);
  assert.equal(p.timers.size, 0);
});

test("a preview that closes on its own says why", async () => {
  for (const [rows, reason] of [
    [[{ ...row, preview: false, state: "imported" }], /in your library/],
    [[], /no longer available/],
  ]) {
    const p = page();
    const opened = p.open(row);
    p.calls[0].resolve({ items: [item] });
    await opened;
    p.panel.children.at(-1).children[0].onclick();
    p.refresh([row]);
    assert.ok(!p.closed.textContent);
    p.refresh(rows);
    assert.equal(p.panel.hidden, true);
    assert.match(p.closed.textContent, reason);
    p.open(row);
    assert.equal(p.closed.textContent, "");
  }
});

test("a recovery keeps the viewer's playback speed", async () => {
  const { video, fireAfter, events } = await playing();
  video.advance(5);
  video.playbackRate = 1.5;
  const load = video.load;
  // As a browser does, loading goes back to the default speed.
  video.load = function () { load.call(this); this.playbackRate = 1; };
  video.fail();
  await fireAfter(2000);
  assert.equal(events.filter(e => e === "load").length, 1);
  assert.equal(video.playbackRate, 1.5);
});

function watchSeek(video, target) {
  video.seeking = true;
  video.currentTime = target;
  video.fire("seeking");
  video.fire("waiting");
  video.seeking = false;
  video.fire("seeked");
  video.fire("playing");
}

async function resumedWatch() {
  const p = await playing((_, options) =>
    options.headers["X-Melete-Check-Gap"] ? pendingIndex() : new Response(null), "stream");
  await p.video.play();
  p.video.advance(1.8);
  p.video.fail();
  for (const ms of [2000, 4000, 8000]) await p.fireAfter(ms);
  p.video.fire("loadedmetadata");
  p.video.fire("playing");
  return p;
}

test("successful watch seeks retain playback progress toward a fresh retry budget", async () => {
  const p = await resumedWatch();
  p.video.advance(8.5);
  watchSeek(p.video, 1.25);
  p.video.advance(4.25);
  watchSeek(p.video, 16);
  p.video.advance(19);
  watchSeek(p.video, 4.5);
  p.video.advance(7.5);
  watchSeek(p.video, 420);
  p.video.fail();
  await p.fireAfter(2000);
  assert.equal(p.checks.length, 4);
  p.video.fire("loadedmetadata");
  assert.equal(p.video.currentTime, 420);
});

test("only playback counts, even across backward and superseded seeks", async () => {
  const p = await resumedWatch();
  p.video.advance(7.8);
  watchSeek(p.video, 380);
  watchSeek(p.video, 6.5);
  p.video.advance(10);
  watchSeek(p.video, 420);
  p.video.fail();
  await p.fireAfter(16000);
  assert.equal(p.checks.length, 4);
});

test("pause or another failure breaks the run of successful watch seeks", async () => {
  for (const pause of [true, false]) {
    const p = await resumedWatch();
    p.video.advance(8);
    watchSeek(p.video, 12);
    p.video.advance(14);
    if (pause) {
      p.video.pause();
      await p.video.play();
    } else {
      p.video.fail();
      await p.fireAfter(16000);
      p.video.fire("loadedmetadata");
    }
    p.video.fire("playing");
    p.video.advance(18);
    p.video.fail();
    await p.fireAfter(pause ? 16000 : 30000);
    assert.equal(p.checks.length, pause ? 4 : 5);
  }
});

test("a seek while refilling carries on playing", async () => {
  const { video, events } = await playing();
  video.buffered = { length: 1, start: () => 0, end: () => 8 };
  video.advance(5.1);
  video.advance(8);
  video.readyState = 2;
  video.fire("waiting");
  assert.equal(video.paused, true);
  video.currentTime = 40;
  video.fire("seeking");
  assert.equal(video.paused, false);
  assert.equal(video.preload, "none");
  assert.equal(events.filter(e => e === "play").length, 2);
});

test("a screen reader hears a check start and finish, not every second of it", async () => {
  const p = await prepared();
  const spoken = p.panel.children.at(-3).children.find((part) => part.class === "visually-hidden");
  assert.equal(p.message.role, undefined);
  assert.equal(spoken.role, "status");
  const heard = new Set();
  p.build.fire("click");
  for (let second = 1; second <= 20; second++) {
    p.elapsed(1000);
    p.buffer(second);
    heard.add(spoken.textContent);
  }
  assert.match(p.message.textContent, /20 of \d+ s/);
  assert.equal(heard.size, 1);
  p.buffer(90);
  assert.match(spoken.textContent, /Startup buffer ready/);
});

test("H.264 conversion needs an explicit offer and click and closes with the preview", async () => {
  const p = page();
  const opened = p.open(row);
  p.calls[0].resolve({ hls: true, items: [{ ...item, mime: "video/mp4" }] });
  await opened;
  const choices = p.panel.children.at(-1).children;
  assert.equal(choices.length, 2);
  assert.deepEqual(p.events, []);
  await choices[1].onclick();
  const video = p.panel.children.at(-1);
  assert.equal(video.src, "/api/v1/watch/" + item.id + "?convert=main");
  video.fail();
  assert.equal(p.panel.hidden, true);
  assert.equal(video.src, undefined);
  assert.match(p.closed.textContent, /original video/);
});

test("only offered HD preview choices are requested and a new session starts at 360p", async () => {
  for (const [limit, value, suffix] of [[720, "720", "&height=720"], [720, "1080", ""], [1080, "1080", "&height=1080"], [1080, "360", ""]]) {
    const p = page();
    const opened = p.open(row);
    p.calls[0].resolve({ hls: true, hls_max_height: limit, items: [{ ...item, mime: "video/mp4" }] });
    await opened;
    const select = p.panel.children.at(-2).children[1];
    assert.equal(select.tag, "select");
    assert.deepEqual(select.children.map(option => option.value), limit === 720 ? [360, 720] : [360, 720, 1080]);
    select.value = value;
    assert.deepEqual(p.events, []);
    await p.panel.children.at(-1).children[1].onclick();
    assert.equal(p.panel.children.at(-1).src, "/api/v1/watch/" + item.id + "?convert=main" + suffix);
  }
});

async function converting(stream = false, Hls) {
  const p = page(undefined, Hls);
  const opened = stream ? p.openStream(row) : p.open(row);
  const other = { ...item, id: "grab." + "c".repeat(32) };
  p.calls[0].resolve({ hls: true, items: [other, { ...item, mime: "video/mp4" }] });
  await opened;
  await p.panel.children.at(-1).children.at(-1).onclick();
  return { ...p, video: p.panel.children.at(-1) };
}

test("only an explicit choice opens the selected original with the same pause setting", async () => {
  for (const stream of [false, true]) {
    const p = await converting(stream);
    p.video.fail(4);
    const original = p.closed.children[0], dismiss = p.closed.children.at(-1);
    assert.equal(original.children[0], "Try original video");
    assert.equal(p.video.src, undefined);
    assert.equal(p.events.filter(event => event === "play").length, stream ? 0 : 1);
    assert.equal(p.checks.length, 0);
    assert.equal(p.timers.size, 0);
    assert.doesNotMatch(p.closed.textContent, /grab|clip/);
    await original.onclick();
    await original.onclick();
    dismiss.onclick();
    assert.equal(p.panel.hidden, false);
    const video = p.panel.children.at(-1);
    assert.notEqual(video, p.video);
    assert.equal(video.src, "/api/v1/watch/" + item.id);
    assert.equal(video.paused, stream);
    assert.equal(p.calls.length, 1);
    assert.equal(p.events.filter(event => event === "play").length, stream ? 0 : 2);
    p.video.fail();
    assert.equal(p.panel.hidden, false);
    p.leave();
    assert.equal(video.src, undefined);
  }
});

test("a failed conversion loses its original action on dismissal, revocation or navigation", async () => {
  for (const close of [p => p.leave(), p => p.endStream(row.id), p => p.refreshStreams([]),
    p => p.closed.children.at(-1).onclick(), p => p.open(row)]) {
    const p = await converting(true);
    p.video.fail();
    const original = p.closed.children[0];
    close(p);
    assert.equal(p.calls[0].signal.aborted, true);
    assert.equal(p.closed.children.length, 0);
    await original.onclick();
    assert.equal(p.events.includes("play"), false);
    assert.notEqual(p.panel.children.at(-1)?.tag, "video");
  }
  const p = await converting();
  p.video.fail();
  p.refresh([{ ...row, preview: false }]);
  assert.equal(p.closed.children.length, 0);
  assert.match(p.closed.textContent, /no longer available/);
});

test("HLS access failures close the session and late converter events cannot stop the original", async () => {
  for (const code of [401, 403, 404, 409, 410, 502]) {
    let error, destroyed = 0;
    class Hls {
      static Events = { ERROR: "error" };
      static isSupported() { return true; }
      on(_, fn) { error = fn; }
      loadSource() {}
      attachMedia() {}
      destroy() { destroyed++; }
    }
    const p = await converting(false, Hls);
    error(null, { fatal: true, response: { code } });
    assert.equal(destroyed, 1);
    if (code === 502) {
      await p.closed.children[0].onclick();
      error(null, { fatal: true, response: { code: 401 } });
      assert.equal(p.panel.children.at(-1).src, "/api/v1/watch/" + item.id);
      assert.equal(p.events.includes("signedOut"), false);
    } else {
      assert.equal(p.closed.children.length, 0);
      assert.ok(p.calls[0].signal.aborted);
      assert.equal(p.events.includes("signedOut"), code === 401);
    }
    p.leave();
    assert.equal(destroyed, 1);
  }
});

test("a large opening header keeps arriving past the first retry deadline", async () => {
  const p = await playing();
  p.elapsed(31000);
  p.video.fire("progress");
  p.elapsed(1000);
  await p.fireAfter(32000);
  p.elapsed(3000);
  p.video.fire("progress");
  p.elapsed(1000);
  await p.fireAfter(4000);
  p.video.readyState = 4;
  p.video.fire("playing");
  assert.equal(p.timers.size, 0);
  assert.deepEqual(p.events, ["play"]);
  assert.equal(p.checks.length, 0);
});

test("metadata progress cannot renew startup forever or delay recovery after playback", async () => {
  for (const condition of ["limit", "silent", "loaded", "played", "seeking", "pause", "close"]) {
    const p = await playing();
    if (condition === "played") {
      p.video.advance(2);
      p.video.readyState = 0;
      p.video.fire("stalled");
    }
    if (condition === "loaded") p.video.readyState = 1;
    if (condition === "seeking") p.video.seeking = true;
    p.elapsed(31000);
    p.video.fire("progress");
    p.elapsed(1000);
    await p.fireAfter(32000);
    if (["pause", "close"].includes(condition)) {
      if (condition === "pause") p.video.pause();
      else p.leave();
      assert.equal(p.timers.size, 0);
      assert.equal(p.checks.length, 0);
      continue;
    }
    if (condition === "silent") {
      p.elapsed(4000);
      await p.fireAfter(4000);
    }
    if (condition === "limit") {
      for (let i = 0; i < 16; ++i) {
        p.elapsed(4000);
        p.video.fire("progress");
        await p.fireAfter(4000);
      }
    }
    await p.fireAfter(2000);
    assert.equal(p.checks.length, 1, condition);
  }
});

test("a dropped connection resumes at the last frame time between updates", async () => {
  for (const kind of ["stream", "downloading", "completed"]) {
    const { video, fireAfter, checks } = await playing(undefined, kind);
    if (video.paused) await video.play();
    video.advance(5.36);
    video.currentTime = 5.6;
    video.fail();
    await fireAfter(2000);
    video.fire("loadedmetadata");
    assert.equal(video.currentTime, 5.6);
    assert.deepEqual(checks.map(([, options]) => options.method), ["HEAD"]);
  }
});

test("a failed reopen, a pending seek or a reset clock cannot discard the recovery point", async () => {
  for (const time of [0, NaN, Infinity, 42]) {
    const { video, fireAfter } = await playing();
    video.advance(18);
    if (time === 42) {
      video.currentTime = 12;
      video.seeking = true;
      video.fire("seeking");
    }
    video.currentTime = time;
    video.fail();
    await fireAfter(2000);
    video.seeking = false;
    video.currentTime = 55;
    video.fail();
    await fireAfter(4000);
    video.fire("loadedmetadata");
    assert.equal(video.currentTime, time === 42 ? 12 : 18);
  }
});

test("conversion failures explain the choice without using a server message", async () => {
  for (const code of [422, 504, 502]) {
    let error, options;
    class Hls {
      static Events = { ERROR: "error" };
      static DefaultConfig = { manifestLoadPolicy: { default: { errorRetry: { maxNumRetry: 1 } } } };
      constructor(config) { options = config; }
      static isSupported() { return true; }
      on(_, fn) { error = fn; }
      loadSource() {}
      attachMedia() {}
      destroy() {}
    }
    const p = await converting(true, Hls);
    const { shouldRetry } = options.manifestLoadPolicy.default.errorRetry;
    assert.equal(shouldRetry(null, 0, false, { code: 504 }, true), false);
    assert.equal(shouldRetry(null, 0, false, { code: 502 }, true), true);
    assert.equal(shouldRetry(null, 1, false, { code: 502 }, false), false);
    assert.equal(Hls.DefaultConfig.manifestLoadPolicy.default.errorRetry.shouldRetry, undefined);
    error(null, { fatal: true, response: { code, text: "private detail" } });
    assert.equal(p.closed.textContent.includes("does not support"), code === 422);
    assert.equal(p.closed.textContent.includes("timed out"), code === 504);
    assert.doesNotMatch(p.closed.textContent, /private detail|grab|clip/);
    assert.equal(p.checks.length, 0);
    assert.equal(p.events.includes("play"), false);
    await p.closed.children[0].onclick();
    const video = p.panel.children.at(-1);
    assert.equal(video.src, "/api/v1/watch/" + item.id);
    assert.equal(video.paused, true);
    p.leave();
  }
});

test("one segment that times out is retried, an unsupported one ends the conversion", async () => {
  let error;
  class Hls {
    static Events = { ERROR: "error" };
    static isSupported() { return true; }
    on(_, fn) { error = fn; }
    loadSource() {}
    attachMedia() {}
    destroy() {}
  }
  const p = await converting(true, Hls);
  for (const code of [504, 502]) error(null, { fatal: false, response: { code } });
  assert.equal(p.closed.textContent, "");
  assert.equal(p.panel.children.at(-1), p.video);
  error(null, { fatal: false, response: { code: 422 } });
  assert.match(p.closed.textContent, /does not support/);
  p.leave();
});

test("a watch-only recovery can wait on an adjacent gap without reloading the video", async () => {
  let ready = false;
  const p = await playing((_, options) =>
    options.headers["X-Melete-Check-Gap"] === "1" && !ready ? pendingIndex() : new Response(null), "stream");
  await p.video.play();
  p.video.advance(103.66);
  p.video.fail();
  await p.fireAfter(2000);
  await p.fireAfter(4000);
  assert.equal(p.events.includes("load"), false);
  assert.equal(p.checks.length, 2);
  for (const [url, options] of p.checks) {
    assert.equal(url, "/api/v1/watch/" + item.id);
    assert.equal(options.method, "HEAD");
    assert.deepEqual(Object.entries(options.headers), [["X-Melete-Check-Gap", "1"]]);
    assert.equal(options.redirect, "error");
    assert.equal(options.cache, "no-store");
  }
  ready = true;
  await p.fireAfter(8000);
  assert.deepEqual(Object.entries(p.checks[2][1].headers), []);
  assert.equal(p.events.filter(e => e === "load").length, 1);
  p.video.fire("loadedmetadata");
  assert.equal(p.video.currentTime, 103.66);
});

test("gap checks skip opening requests, seeks, managed and completed previews", async () => {
  for (const mode of ["opening", "seek", "downloading", "completed"]) {
    const p = await playing(undefined, ["seek", "opening"].includes(mode) ? "stream" : mode);
    if (p.video.paused) await p.video.play();
    if (mode !== "opening") p.video.advance(19);
    if (mode === "seek") p.video.fire("seeking");
    p.video.fail();
    await p.fireAfter(2000);
    assert.equal(p.checks[0][1].headers["X-Melete-Check-Gap"], undefined);
  }
});

test("waiting for a recent gap yields to Stop retries and a revoked login", async () => {
  for (const cancel of [true, false]) {
    let finish;
    const p = await playing(() => new Promise(resolve => { finish = resolve; }), "stream");
    await p.video.play();
    p.video.advance(12);
    p.video.fail();
    await p.fireAfter(2000);
    assert.equal(p.checks[0][1].headers["X-Melete-Check-Gap"], "1");
    if (cancel) p.stop.fire("click");
    finish(new Response("private", { status: cancel ? 200 : 401 }));
    await tick();
    assert.equal(p.timers.size, 0);
    assert.equal(p.checks[0][1].signal.aborted, cancel);
    if (cancel) assert.equal(p.events.includes("load"), false);
    else assert.equal(p.events.at(-1), "signedOut");
  }
});

async function clusteredGaps(deferred, later = () => new Response(null)) {
  let n = 0;
  const p = await playing(() => ++n <= deferred ? pendingIndex() : later(n), "stream");
  await p.video.play();
  p.video.advance(32.54);
  p.video.fail();
  for (const ms of [2000, 4000, 8000, 16000, 30000, 45000]) {
    await p.fireAfter(ms);
    if (n <= deferred) continue;
    p.video.fire("loadedmetadata");
    p.video.fire("seeking");
    p.video.fire("seeked");
    p.video.fire("playing");
    p.video.advance(32.54 + n - deferred);
    p.video.fail();
  }
  return p;
}

test("two confirmed waits still leave six reopens for a run of late pieces", async () => {
  const p = await clusteredGaps(2);
  assert.equal(p.events.filter(e => e === "load").length, 4);
  assert.match(p.notice.textContent, /Retry 7 of 8 in 45 s/);
  for (const pos of [36.54, 37.54]) {
    await p.fireAfter(45000);
    p.video.fire("loadedmetadata");
    assert.equal(p.video.currentTime, pos);
    p.video.advance(pos + 1);
    p.video.fail();
  }
  assert.equal(p.checks.length, 8);
  assert.equal(p.events.filter(e => e === "load").length, 6);
  assert.equal(p.checks.filter(([, opts]) => opts.headers["X-Melete-Check-Gap"]).length, 2);
  assert.equal(p.timers.size, 0);
  assert.equal(p.retry.hidden, false);
});

test("a deferred reopen still respects cancellation and expired sessions", async () => {
  const stopped = await clusteredGaps(1);
  assert.match(stopped.notice.textContent, /Retry 7 of 7/);
  stopped.stop.fire("click");
  assert.equal(stopped.timers.size, 0);
  const revoked = await clusteredGaps(1, n => new Response(null, { status: n === 7 ? 401 : 200 }));
  await revoked.fireAfter(45000);
  assert.equal(revoked.events.at(-1), "signedOut");
  assert.equal(revoked.timers.size, 0);
});

test("ordinary failures and waits without subsequent progress stop after six checks", async () => {
  for (const reply of [() => new Response(null, { status: 503 }), pendingIndex]) {
    const p = await playing(reply, "stream");
    await p.video.play();
    p.video.advance(20);
    p.video.fail();
    for (const ms of [2000, 4000, 8000, 16000, 30000, 45000]) await p.fireAfter(ms);
    assert.equal(p.checks.length, 6);
    assert.equal(p.timers.size, 0);
  }
  const p = await clusteredGaps(0);
  assert.equal(p.events.filter(e => e === "load").length, 6);
  assert.equal(p.timers.size, 0);
});

test("a viewer seek drops the allowance from the previous gap", async () => {
  const p = await clusteredGaps(2);
  await p.fireAfter(45000);
  p.video.fire("loadedmetadata");
  p.video.currentTime = 180;
  p.video.fire("seeking");
  p.video.fire("seeked");
  p.video.advance(181);
  p.video.fail();
  assert.equal(p.checks.length, 7);
  assert.equal(p.timers.size, 0);
  assert.equal(p.retry.hidden, false);
});

async function stalledStream(last) {
  let count = 0;
  const p = await playing(() => {
    if (++count <= 2) return pendingIndex();
    return count === 6 ? last() : new Response(null);
  }, "stream");
  await p.video.play();
  p.video.advance(32);
  p.video.fail();
  for (const ms of [2000, 4000, 8000, 16000]) {
    p.elapsed(ms);
    await p.fireAfter(ms);
    if (count <= 2) continue;
    p.video.fire("loadedmetadata");
    p.video.fire("playing");
    p.video.advance(32.25);
    p.video.fail();
  }
  return p;
}

test("a three-minute watch gap can clear before the last of six checks", async () => {
  const p = await stalledStream(() => new Response(null));
  assert.match(p.notice.textContent, /Retry 5 of 6 in 60 s/);
  p.elapsed(60000);
  await p.fireAfter(60000);
  p.video.fail(4);
  assert.match(p.notice.textContent, /Retry 6 of 6 in 120 s/);
  p.online();
  assert.equal(p.checks.length, 5);
  p.elapsed(120000);
  await p.fireAfter(120000);
  p.video.fire("loadedmetadata");
  assert.equal(p.video.currentTime, 32.25);
  assert.equal(p.checks.length, 6);
  assert.equal(p.events.filter(e => e === "load").length, 4);
  for (const [url, options] of p.checks.slice(2)) {
    assert.equal(url, "/api/v1/watch/" + item.id);
    assert.equal(options.method, "HEAD");
    assert.deepEqual(Object.entries(options.headers), []);
    assert.equal(options.cache, "no-store");
    assert.equal(options.mode, "same-origin");
  }
  p.video.fail();
  assert.equal(p.timers.size, 0);
  assert.equal(p.retry.hidden, false);
});

test("a long gap still yields to cancellation, leaving and a revoked session", async () => {
  for (const action of ["stop", "leave", "revoke"]) {
    const p = await stalledStream(() => new Response(null, { status: 401 }));
    await p.fireAfter(60000);
    p.video.fail();
    if (action === "stop") p.stop.fire("click");
    if (action === "leave") p.leave();
    if (action === "revoke") {
      await p.fireAfter(120000);
      assert.equal(p.events.at(-1), "signedOut");
    }
    assert.equal(p.timers.size, 0);
    assert.equal(p.checks.length, action === "revoke" ? 6 : 5);
  }
});

test("Stop retries cancels even the first long wait and manual retry starts fresh", async () => {
  const p = await stalledStream(() => new Response(null));
  assert.equal(p.stop.hidden, false);
  p.stop.fire("click");
  p.online();
  assert.equal(p.timers.size, 0);
  assert.equal(p.checks.length, 4);
  p.retry.fire("click");
  p.video.fire("loadedmetadata");
  p.video.fail();
  await p.fireAfter(2000);
  assert.equal(p.checks.length, 5);
});

test("a failed check cannot be mistaken for a failed reopening", async () => {
  for (const status of [0, 403, 404, 502, 503]) {
    let n = 0;
    const p = await playing(() => {
      if (++n <= 2) return pendingIndex();
      if (n === 4) {
        if (!status) throw new TypeError("offline");
        return new Response(null, { status });
      }
      return new Response(null);
    }, "stream");
    await p.video.play();
    p.video.advance(7);
    p.video.fail();
    for (const ms of [2000, 4000, 8000]) await p.fireAfter(ms);
    p.video.fail(4);
    await p.fireAfter(16000);
    if (status === 403 || status === 404) {
      assert.equal(p.timers.size, 0);
      assert.equal(p.checks.length, 4);
      continue;
    }
    await p.fireAfter(30000);
    p.video.fail(4);
    await p.fireAfter(45000);
    assert.equal(p.checks.length, 6);
  }
});

async function failedWatchSeek(reply, signal = "waiting") {
  const p = await playing(reply, "stream");
  await p.video.play();
  p.video.advance(3);
  p.video.seeking = true;
  p.video.currentTime = 75;
  p.video.fire("seeking");
  p.video.fail();
  if (signal) p.sources[0].send(signal);
  return p;
}

test("a failed watch seek can wait on its own missing piece before reopening", async () => {
  const p = await failedWatchSeek((_, opts) =>
    opts.headers["X-Melete-Check-Gap"] ? pendingIndex() : new Response(null));
  await p.fireAfter(2000);
  assert.equal(p.events.includes("load"), false);
  const [url, options] = p.checks[0];
  assert.equal(url, "/api/v1/watch/" + item.id);
  assert.equal(options.method, "HEAD");
  assert.deepEqual(Object.entries(options.headers), [["X-Melete-Check-Gap", "1"]]);
  assert.match(p.notice.textContent, /Retry 2 of 6 in 4 s/);
  await p.fireAfter(4000);
  assert.equal(p.events.includes("load"), false);
  assert.equal(p.checks[1][1].headers["X-Melete-Check-Gap"], "1");
  await p.fireAfter(8000);
  assert.deepEqual(Object.entries(p.checks[2][1].headers), []);
  assert.equal(p.events.filter(e => e === "load").length, 1);
  p.video.fire("loadedmetadata");
  assert.equal(p.video.currentTime, 75);
  p.video.fail();
  for (const ms of [16000, 30000, 45000]) {
    await p.fireAfter(ms);
    p.video.fail();
  }
  assert.equal(p.checks.length, 6);
  assert.equal(p.events.filter(e => e === "load").length, 4);
  assert.equal(p.retry.hidden, false);
});

test("a new seek, lost advice or a recovery drops the pending seek hint", async () => {
  for (const action of ["new", "lost", "recovered", "expired", "silent"]) {
    const p = await failedWatchSeek(undefined, action === "silent" ? null : "waiting");
    if (action === "new") {
      p.video.currentTime = 24;
      p.video.fire("seeking");
      p.video.fail();
    }
    if (action === "lost") p.sources[0].onerror();
    if (action === "recovered") p.sources[0].send("recovered");
    if (action === "expired") await p.fireAfter(12000);
    await p.fireAfter(2000);
    assert.deepEqual(Object.entries(p.checks[0][1].headers), []);
  }
});

test("a seek check honors a longer server wait, revoked access and cancellation", async () => {
  for (const action of ["backoff", "denied", "stop", "new", "leave"]) {
    let finish;
    const p = await failedWatchSeek(() => new Promise(resolve => { finish = resolve; }));
    await p.fireAfter(2000);
    const options = p.checks[0][1];
    assert.equal(options.headers["X-Melete-Check-Gap"], "1");
    if (action === "new") {
      p.video.currentTime = 91;
      p.video.fire("seeking");
    }
    if (action === "stop") p.stop.fire("click");
    if (action === "leave") p.leave();
    finish(action === "denied" ? new Response(null, { status: 401 }) :
      action === "backoff" ? new Response(null, { status: 503, headers: { "Retry-After": "13" } }) :
      pendingIndex());
    await tick();
    assert.equal(options.signal.aborted, ["stop", "new", "leave"].includes(action));
    assert.equal([...p.timers.values()].some(t => t.ms === 2000), false);
    if (action === "backoff") assert.match(p.notice.textContent, /in 13 s/);
    if (action === "denied") assert.equal(p.events.at(-1), "signedOut");
    if (action !== "denied" && action !== "leave") assert.equal(p.events.includes("load"), false);
  }
});

test("the second seek probe obeys revocation, server backoff and timeout", async () => {
  for (const action of ["denied", "backoff", "timeout", "ready", "lost"]) {
    let n = 0;
    const p = await failedWatchSeek((_, { signal }) => {
      if (++n === 1) return pendingIndex();
      if (action === "denied") return new Response(null, { status: 403 });
      if (action === "backoff") return new Response(null, { status: 503, headers: { "Retry-After": "22" } });
      if (action === "timeout") return new Promise((_, reject) => signal.addEventListener("abort", reject));
      return new Response(null);
    });
    await p.fireAfter(2000);
    if (action === "lost") p.sources[0].onerror();
    await p.fireAfter(4000);
    assert.equal(p.checks[1][1].headers["X-Melete-Check-Gap"], action === "lost" ? undefined : "1");
    if (action === "timeout") {
      await p.fireAfter(15000);
      assert.match(p.notice.textContent, /in 8 s/);
    }
    if (action === "denied") assert.equal(p.panel.hidden, true);
    if (action === "backoff") assert.match(p.notice.textContent, /in 22 s/);
    if (action === "ready" || action === "lost") {
      assert.equal(p.events.filter(e => e === "load").length, 1);
      p.video.fail();
      assert.match(p.notice.textContent, /in 8 s/);
    }
  }
});

test("a late waiting notice cannot hold a buffered or superseding seek", async () => {
  for (const action of ["buffered", "superseded", "both"]) {
    const p = await playing((_, opts) =>
      opts.headers["X-Melete-Check-Gap"] ? pendingIndex() : new Response(null), "stream");
    await p.video.play();
    p.video.fire("playing");
    p.video.advance(7.5);
    p.video.buffered = { length: 1, start: () => 0, end: () => 12 };
    p.video.seeking = true;
    if (action !== "buffered") {
      p.video.currentTime = 380;
      p.video.fire("seeking");
      p.elapsed(358);
    }
    const target = action === "superseded" ? 420 : 6.5;
    p.video.currentTime = target;
    p.video.fire("seeking");
    p.elapsed(2100);
    p.video.fail();
    p.sources[0].send("waiting");
    await p.fireAfter(2000);
    assert.deepEqual(Object.entries(p.checks[0][1].headers), []);
    assert.equal(p.events.filter(e => e === "load").length, 1);
    p.video.fire("loadedmetadata");
    assert.equal(p.video.currentTime, target);
  }
});

test("a slow pending seek check leaves the second attempt for an ordinary reopen", async () => {
  for (const elapsed of [999, 1000, 1780]) {
    let finish;
    const p = await failedWatchSeek((_, options) => options.headers["X-Melete-Check-Gap"]
      ? new Promise(resolve => { finish = resolve; }) : new Response(null));
    await p.fireAfter(2000);
    p.elapsed(elapsed);
    finish(pendingIndex());
    await tick();
    assert.match(p.notice.textContent, /Retry 2 of 6 in 4 s/);
    await p.fireAfter(4000);
    const slow = elapsed >= 1000;
    assert.equal(p.checks[1][1].headers["X-Melete-Check-Gap"], slow ? undefined : "1");
    assert.equal(p.events.includes("load"), slow);
    if (!slow) {
      p.stop.fire("click");
      continue;
    }
    p.video.fire("loadedmetadata");
    assert.equal(p.video.currentTime, 75);
    p.video.fail();
    for (const ms of [8000, 16000, 30000, 45000]) {
      await p.fireAfter(ms);
      p.video.fail();
    }
    assert.equal(p.checks.length, 6);
    assert.equal(p.retry.hidden, false);
  }
});

async function missedReopen(next = () => new Response(null)) {
  let finish;
  let n = 0;
  const p = await failedWatchSeek(() => ++n === 1 ? new Promise(resolve => { finish = resolve; }) : next(n));
  await p.fireAfter(2000);
  p.elapsed(1780);
  finish(pendingIndex());
  await tick();
  await p.fireAfter(4000);
  p.video.fire("loadedmetadata");
  p.video.fire("seeking");
  return p;
}

test("fresh advice after a failed reopen advances one check without extending retries", async () => {
  const p = await missedReopen();
  p.video.fail();
  p.sources[0].send("waiting");
  await p.fireAfter(2000);
  assert.equal(p.checks.length, 3);
  const [url, options] = p.checks.at(-1);
  assert.equal(url, "/api/v1/watch/" + item.id);
  assert.equal(options.method, "HEAD");
  assert.deepEqual(Object.entries(options.headers), [["X-Melete-Check-Gap", "1"]]);
  assert.equal(p.events.filter(e => e === "load").length, 2);
  assert.equal([...p.timers.values()].some(t => t.ms === 8000), false);
  for (const delay of [16000, 30000, 45000]) {
    p.video.fire("loadedmetadata");
    assert.equal(p.video.currentTime, 75);
    p.video.fire("seeking");
    p.video.fail();
    p.sources[0].send("waiting");
    await p.fireAfter(delay);
    assert.deepEqual(Object.entries(p.checks.at(-1)[1].headers), []);
  }
  p.video.fail();
  assert.equal(p.checks.length, 6);
  assert.equal(p.retry.hidden, false);
});

function pendingGap() {
  return new Response(null, { status: 503, headers: { "Retry-After": "2", "Accept-Ranges": "bytes" } });
}

test("a pending early check waits out the saved time, even after a slow reply", async () => {
  for (const action of ["wait", "stop", "seek", "leave"]) {
    let finish;
    const p = await missedReopen(n => n === 3 ? new Promise(resolve => { finish = resolve; }) : new Response(null));
    p.video.fail();
    p.sources[0].send("waiting");
    await p.fireAfter(2000);
    p.elapsed(12000);
    finish(pendingGap());
    await tick();
    assert.equal([...p.timers.values()].some(t => t.ms === 15000), false);
    assert.equal(p.events.filter(e => e === "load").length, 1);
    if (action === "wait") {
      await p.fireAfter(6000);
      assert.equal(p.events.filter(e => e === "load").length, 2);
      p.video.fire("loadedmetadata");
      assert.equal(p.video.currentTime, 75);
      p.video.fail();
      assert.match(p.notice.textContent, /Retry 4 of 6 in 16 s/);
    } else {
      if (action === "leave") p.leave();
      if (action === "stop") p.stop.fire("click");
      if (action === "seek") {
        p.video.currentTime = 60;
        p.video.fire("seeking");
      }
      await tick();
      assert.ok(p.checks.at(-1)[1].signal.aborted);
      assert.equal([...p.timers.values()].some(t => t.ms === 6000), false);
      assert.equal(p.events.filter(e => e === "play").length, 2);
    }
    assert.equal(p.checks.length, 3);
  }
});

test("an early gap check cannot authorize a reload on other errors or override backoff", async () => {
  for (const action of ["generic", "denied", "backoff", "timeout", "pause"]) {
    const p = await missedReopen(n => {
      if (n !== 3) return new Response(null);
      if (action === "denied") return new Response(null, { status: 401 });
      if (action === "generic") return pendingIndex();
      if (action === "backoff") {
        return new Response(null, { status: 503, headers: { "Retry-After": "31", "Accept-Ranges": "bytes" } });
      }
      return new Promise((_, reject) => p.checks.at(-1)[1].signal.addEventListener("abort", reject));
    });
    p.video.fail();
    p.sources[0].send("waiting");
    await p.fireAfter(2000);
    assert.equal(p.checks.length, 3);
    if (action === "denied") assert.equal(p.panel.hidden, true);
    if (action === "backoff") assert.match(p.notice.textContent, /in 31 s/);
    if (action === "pause") {
      p.video.error = null;
      p.video.pause();
      await tick();
      assert.equal(p.checks.at(-1)[1].signal.aborted, true);
    }
    if (action === "timeout") await p.fireAfter(15000);
    if (action === "timeout" || action === "generic") assert.match(p.notice.textContent, /in 16 s/);
    assert.equal(p.events.filter(e => e === "play").length, 2);
    assert.equal([...p.timers.values()].some(t => t.ms === 6000), false);
  }
});

test("the first seek's notice, lost advice and a new jump cannot advance the third check", async () => {
  for (const action of ["silent", "lost", "recovered", "jump", "moving", "stop"]) {
    const p = await missedReopen();
    if (action === "jump") {
      p.video.currentTime = 80;
      p.video.fire("seeking");
    }
    if (action === "moving") { p.video.seeking = false; p.video.fire("playing"); }
    p.video.fail();
    if (action !== "silent") p.sources[0].send("waiting");
    if (action === "lost") p.sources[0].onerror();
    if (action === "recovered") p.sources[0].send("recovered");
    if (action === "stop") {
      p.stop.fire("click");
      assert.equal([...p.timers.values()].some(t => [2000, 8000].includes(t.ms)), false);
      continue;
    }
    if ([...p.timers.values()].some(t => t.ms === 2000)) await p.fireAfter(2000);
    assert.equal(p.checks.length, 2);
    await p.fireAfter(8000);
    assert.deepEqual(Object.entries(p.checks.at(-1)[1].headers), []);
  }
});
