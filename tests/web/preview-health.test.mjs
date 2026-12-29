import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const src = ["preview-readiness", "preview-buffer", "wanted-downloads"].map(name =>
  readFileSync(new URL(`../../src/web/${name}.js`, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "")).join("\n");

async function player({ managed = false, unsupported = false } = {}) {
  const subscriptions = [], timers = new Map();
  const h = (tag, props, ...children) => Object.assign(new EventTarget(), {
    tag, ...props, children, textContent: "", paused: true, playbackRate: 1, currentTime: 0,
    focus() {}, replaceChildren(...items) { this.children = items; }, append(...items) { this.children.push(...items); },
    fire(type) { this.dispatchEvent(new Event(type)); },
    async play() { this.paused = false; this.fire("play"); }, pause() { this.paused = true; this.fire("pause"); },
    load() {}, removeAttribute() {},
  });
  const id = "grab." + "b".repeat(32);
  const render = runInNewContext(src + "\npreviewPanel", {
    h, AbortController, clock: String, document: {}, performance: { now: () => 0 },
    api: async () => ({ items: [{ id, title: "private.mp4" }] }),
    EventSource: class {
      constructor(url) {
        if (unsupported) throw new Error("private path");
        this.url = url;
        subscriptions.push(this);
      }
      close() { this.closed = true; }
      send(data) { this.onmessage({ data }); }
    },
    setTimeout(fn, ms) { timers.set(fn, ms); return fn; }, clearTimeout(fn) { timers.delete(fn); },
  });
  let leave;
  const p = render({ current: () => true, onLeave: fn => { leave = fn; } });
  if (managed) await p.open({ id: 2, state: "downloading" });
  else await p.openStream({ id: "a".repeat(32) });
  await p.panel.children.at(-1).children[0].onclick();
  const video = p.panel.children.at(-1);
  assert.equal(subscriptions.length, 0);
  await video.play();
  video.fire("playing");
  return { video, timers, subscriptions, status: p.panel.children.at(-4), leave };
}

test("a watch-only player describes verified recovery without showing untrusted data", async () => {
  const { subscriptions, status, timers, video, leave } = await player();
  assert.equal(subscriptions.length, 1);
  const [source] = subscriptions;
  assert.equal(source.url, "/api/v1/watch/grab." + "b".repeat(32) + "/health");
  assert.equal(status.role, "status");
  assert.equal(status.hidden, true);
  source.send("waiting");
  assert.match(status.textContent, /unverified|verif/);
  assert.equal(status.hidden, false);
  source.send("secret: private.mp4");
  assert.doesNotMatch(status.textContent, /secret|private/);
  source.send("recovered");
  assert.match(status.textContent, /backup/);
  assert.equal(timers.size, 1);
  [...timers.keys()][0]();
  assert.equal(status.hidden, true);
  source.send("waiting");
  video.fire("seeking");
  assert.equal(status.hidden, true);
  source.send("recovered");
  leave();
  assert.equal(source.closed, true);
  assert.equal(timers.size, 0);
  source.send("waiting");
  assert.equal(status.hidden, true);
});

test("observer failure never reopens the source or interferes with playback", async () => {
  const { video, subscriptions, status, timers, leave } = await player();
  assert.equal(subscriptions.length, 1);
  const [source] = subscriptions;
  source.send("waiting");
  source.onerror();
  assert.equal(source.closed, true);
  assert.equal(status.hidden, true);
  assert.equal(timers.size, 0);
  video.fire("play");
  assert.equal(video.paused, false);
  assert.equal(subscriptions.length, 1);
  leave();
  for (const options of [{ managed: true }, { unsupported: true }]) {
    const p = await player(options);
    assert.equal(p.subscriptions.length, 0);
    assert.equal(p.video.paused, false);
    p.leave();
  }
});
