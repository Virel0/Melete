import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = ["forms", "watch-only"].map(name =>
  readFileSync(new URL(`../../src/web/${name}.js`, import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, "")).join("\n");

const tick = () => new Promise(resolve => setImmediate(resolve));
const release = { id: 14, title: "Example", accepted: true, source: "torrent" };
const id = "a".repeat(32);
const ctx = { current: () => true, onLeave() {} };

function h(tag, props, ...nodes) {
  const el = {
    tag, ...props, focus() {}, querySelector() { return null; },
    setAttribute(key, value) { this[key] = value; },
    addEventListener(name, fn) { this["on" + name] = fn; },
    replaceChildren(...children) {
      this.childNodes = children.flat();
      for (const child of this.childNodes) if (child?.tag) child.parentNode = this;
    },
  };
  el.replaceChildren(...nodes);
  return el;
}

function page() {
  const calls = [];
  function api(path, opts) {
    return new Promise((resolve, reject) => calls.push({ path, ...opts, resolve, reject }));
  }
  const view = runInNewContext(source + "\n({ streamActions, privateStreams })", {
    api, h, SignedOut: class extends Error {}, AbortController,
  });
  return { calls, ...view };
}

test("only eligible video releases share a single capability check", async () => {
  const p = page();
  const action = p.streamActions(ctx, { wanted_series_id: 1 });
  assert.equal(p.streamActions(ctx, { wanted_album_id: 1 })(release), null);
  for (const change of [{ accepted: false }, { blocklisted: true }, { source: "soulseek" }, { id: "../private" }]) {
    assert.equal(action({ ...release, ...change }), null);
  }
  assert.equal(p.calls.length, 0);
  const buttons = [action(release), action({ ...release, id: 15 })];
  p.calls[0].resolve({ enabled: false });
  await tick();
  assert.equal(p.calls.length, 1);
  assert.ok(buttons.every(b => b.hidden));
});

test("only confirmation submits, and a lost response exposes no details or retry", async () => {
  const p = page();
  const start = p.streamActions(ctx, { wanted_movie_id: 1 })(release);
  const actions = h("div", {}, start);
  p.calls[0].resolve({ enabled: true });
  await tick();
  start.onclick();
  assert.match(actions.childNodes[0].childNodes[0], /seeding/);
  actions.childNodes[2].onclick();
  assert.equal(p.calls.length, 1);
  start.onclick();
  const confirm = actions.childNodes[1];
  const pending = confirm.onclick();
  assert.ok(confirm.disabled);
  assert.equal(p.calls[1].path, "/releases/14/stream");
  assert.equal(p.calls[1].method, "POST");
  p.calls[1].reject(new Error("private"));
  await pending;
  assert.equal(p.calls.length, 2);
  assert.doesNotMatch(actions.childNodes[0].childNodes[0], /private/);
  assert.equal(actions.childNodes[1].href, "#/admin/movies/activity");
});

test("a clear refusal says why and can be tried again, an unclear one never can", async () => {
  for (const [status, clear] of [[403, true], [409, true], [503, true], [404, false], [500, false], [502, false]]) {
    const p = page();
    const start = p.streamActions(ctx, { wanted_movie_id: 1 })(release);
    const actions = h("div", {}, start);
    p.calls[0].resolve({ enabled: true });
    await tick();
    start.onclick();
    const pending = actions.childNodes[1].onclick();
    p.calls[1].reject(Object.assign(new Error("the download server is low on room"), { status }));
    await pending;
    assert.equal(p.calls.length, 2);
    const said = actions.childNodes[0].childNodes[0];
    if (clear) {
      assert.equal(said, "The stream wasn't started: the download server is low on room.");
      actions.childNodes[2].onclick();
      assert.equal(actions.childNodes[0], start);
    } else {
      assert.match(said, /^Couldn't confirm the stream\./);
      assert.ok(!actions.childNodes.includes(start));
    }
  }
});

test("listing never opens media, and only a confirmed close deletes a ticket", async () => {
  const p = page(), ended = [];
  const view = p.privateStreams(ctx, { refreshStreams() {}, endStream: key => ended.push(key) });
  p.calls[0].resolve({ enabled: true, items: [{ id, title: "Example" }, { id: "../private" }] });
  await tick();
  const list = view.panel.childNodes.at(-1);
  assert.equal(list.childNodes.length, 1);
  const actions = list.childNodes[0].childNodes[1];
  actions.childNodes[1].onclick();
  assert.equal(p.calls.length, 1);
  const pending = actions.childNodes[1].onclick();
  assert.deepEqual(ended, [id]);
  assert.equal(p.calls[1].method, "DELETE");
  assert.equal(p.calls[1].path, "/streams/" + id);
  p.calls[1].resolve(null);
  await tick();
  assert.equal(p.calls[2].path, "/streams");
  p.calls[2].resolve({ enabled: true, items: [] });
  await pending;
  assert.equal(list.childNodes.length, 0);
});

test("a late stream list cannot bring back a closed ticket", async () => {
  const p = page();
  const visible = [];
  const view = p.privateStreams(ctx, { refreshStreams(items) { visible.push(items.length); } });
  const next = view.show();
  p.calls[1].resolve({ enabled: true, items: [] });
  await next;
  p.calls[0].resolve({ enabled: true, items: [{ id, title: "Old" }] });
  await tick();
  assert.deepEqual(visible, [0]);
  assert.equal(view.panel.childNodes.at(-1).childNodes.length, 0);
});

test("navigating away aborts the list and music never asks for one", async () => {
  const p = page();
  assert.equal(p.privateStreams({ ...ctx, kind: "music" }, {}), null);
  assert.equal(p.calls.length, 0);
  let leave, current = true;
  const view = p.privateStreams({ current: () => current, onLeave(fn) { leave = fn; } }, {});
  current = false;
  leave();
  assert.ok(p.calls[0].signal.aborted);
  p.calls[0].resolve({ enabled: true, items: [{ id, title: "Old" }] });
  await tick();
  assert.ok(view.panel.hidden);
  assert.equal(view.panel.childNodes.at(-1).childNodes.length, 0);
});

test("remote deletion needs advertised support and a fresh choice on every start", async () => {
  for (const support of [true, "true", undefined]) {
    const p = page();
    const start = p.streamActions(ctx, { wanted_movie_id: 1 })(release);
    const actions = h("div", {}, start);
    p.calls[0].resolve({ enabled: true, cleanup: support });
    await tick();
    start.onclick();
    const question = actions.childNodes[0].childNodes[0];
    if (support === true) {
      const input = question.childNodes[1].childNodes[0];
      assert.equal(input.checked, false);
      input.checked = true;
      actions.childNodes[2].onclick();
      start.onclick();
      assert.equal(actions.childNodes[0].childNodes[0].childNodes[1].childNodes[0].checked, false);
    } else assert.equal(typeof question, "string");
    const pending = actions.childNodes[1].onclick();
    assert.equal(p.calls[1].path, "/releases/14/stream");
    p.calls[1].resolve({ id, cleanup: false });
    await pending;
  }
});

test("only the server can confirm remote deletion permission", async () => {
  for (const cleanup of [true, false]) {
    const p = page();
    const start = p.streamActions(ctx, { wanted_movie_id: 1 })(release);
    const actions = h("div", {}, start);
    p.calls[0].resolve({ enabled: true, cleanup: true });
    await tick();
    start.onclick();
    const question = actions.childNodes[0].childNodes[0];
    assert.match(question.childNodes[2].childNodes[0], /30 minutes.*seeding rules.*six hours/);
    question.childNodes[1].childNodes[0].checked = true;
    const pending = actions.childNodes[1].onclick();
    assert.equal(p.calls[1].path, "/releases/14/stream?cleanup=true");
    p.calls[1].resolve({ id, cleanup });
    await pending;
    assert.match(actions.childNodes[0].childNodes[0], cleanup ? /authorized/ : /declined/);
    const view = p.privateStreams(ctx, { refreshStreams() {} });
    p.calls[2].resolve({ enabled: true, cleanup: true, items: [{ id, title: "Example", cleanup }] });
    await tick();
    const end = view.panel.childNodes.at(-1).childNodes[0].childNodes[1];
    end.childNodes[1].onclick();
    assert.equal(end.childNodes[0].childNodes[0].includes("delete the entire torrent"), cleanup);
  }
});

test("possible backups require confirmation and update after a successful start", async () => {
  const p = page();
  const action = p.streamActions(ctx, { id: 5, wanted_movie_id: 2 });
  const start = action(release);
  const second = action({ ...release, id: 15 });
  const actions = h("div", {}, start);
  const backup = h("div", {}, second);
  assert.equal(p.calls.length, 1);
  assert.equal(p.calls[0].path, "/streams?candidates=5");
  p.calls[0].resolve({ enabled: true });
  await tick();
  start.onclick();
  const pending = actions.childNodes[1].onclick();
  p.calls[1].resolve({ id });
  await pending;
  assert.equal(p.calls[2].path, "/streams?candidates=5");
  p.calls[2].resolve({ enabled: true, candidates: [15] });
  await tick();
  assert.match(second.textContent, /possible backup/);
  assert.match(second["aria-label"], /without importing/);
  second.onclick();
  assert.match(backup.childNodes[0].childNodes[0], /verifies each replacement/);
  assert.equal(p.calls.length, 3);
  const next = backup.childNodes[1].onclick();
  assert.equal(p.calls[3].path, "/releases/15/stream");
  assert.equal(p.calls[3].method, "POST");
  p.calls[3].reject(new Error("aborted"));
  await next;
  assert.equal(p.calls.length, 4);
});
