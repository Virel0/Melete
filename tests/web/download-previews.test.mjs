import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

// Drive the actual page and playback controller with an isolated clock and network.
const source = ["preview-buffer", "wanted-downloads"].map(name =>
  readFileSync(new URL(`../../src/web/${name}.js`, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "")).join("\n");
class SignedOut extends Error {}
const row = { id: 22, preview: true };
const item = { id: "grab." + "b".repeat(32), title: "a <clip>.mp4" };

function page(reply = () => new Response(null)) {
  const calls = [];
  const events = [];
  function h(tag, props, ...children) {
    return Object.assign(new EventTarget(), {
      tag, ...props, children, paused: true, currentTime: 0, playbackRate: 1, readyState: 0, buffered: { length: 0 },
      replaceChildren(...nodes) { this.children = nodes; },
      append(...nodes) { this.children.push(...nodes); },
      fire(name) { this.dispatchEvent(new Event(name)); },
      focus() {},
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
  const timers = new Map(), network = new EventTarget(), checks = [];
  let next = 0;
  const render = runInNewContext(source + "\npreviewPanel", {
    api, SignedOut, h, AbortController, clock: String,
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
  return { ...preview, leave, calls, events, checks, timers, fireAfter, online: () => network.dispatchEvent(new Event("online")) };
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
  const choices = p.panel.children[2].children;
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
async function playing(reply) {
  const p = page(reply);
  const opened = p.open(row);
  p.calls[0].resolve({ items: [item] });
  await opened;
  p.panel.children[2].children[0].onclick();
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

test("a long outage resumes the seek using authenticated headers only", async () => {
  let ready = false;
  const { video, timers, checks, fireAfter, online, events } = await playing(() => {
    if (!ready) throw new Error("offline");
    return new Response(null);
  });
  video.advance(52);
  video.currentTime = 85.25;
  video.fire("seeking");
  video.fail();
  for (const ms of [2000, 4000, 8000]) await fireAfter(ms);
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
