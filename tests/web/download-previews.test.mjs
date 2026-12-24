import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

// Replace only the page imports. Exercise the actual preview code with a tiny DOM
// and deferred requests so navigation and slow replies can be tested in either order.
const source = readFileSync(new URL("../../src/web/wanted-downloads.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "");
const code = `export function harness(h, api, SignedOut) {
  ${source.replace(/^export /gm, "")}
  return previewPanel;
}`;
const { harness } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
class SignedOut extends Error {}
const row = { id: 22, preview: true };
const item = { id: "grab." + "b".repeat(32), title: "a <clip>.mp4" };

function page() {
  const calls = [];
  const events = [];
  function h(tag, props, ...children) {
    return {
      tag, ...props, children,
      replaceChildren(...nodes) { this.children = nodes; },
      append(node) { this.children.push(node); },
      addEventListener(event, handler) { this[event] = handler; },
      focus() {},
      async play() { events.push("play"); },
      pause() { events.push("pause"); },
      removeAttribute(key) { delete this[key]; },
      load() { events.push("load"); },
    };
  }
  function api(path, options) {
    return new Promise((resolve, reject) => calls.push({ path, ...options, resolve, reject }));
  }
  let leave;
  const preview = harness(h, api, SignedOut)({
    current: () => true,
    signedOut: () => events.push("signedOut"),
    onLeave: (fn) => { leave = fn; },
  });
  return { ...preview, leave, calls, events };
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
