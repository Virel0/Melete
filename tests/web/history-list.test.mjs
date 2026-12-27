import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/history-list.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

const module = (parts = {}) => runInNewContext(source + "\n({ entryName, entryFacts, historyEntries })", {
  when: (at) => `at ${at}`, plural: (n, one, many) => `${n} ${n === 1 ? one : many}`,
  SignedOut: class extends Error {}, announce() {}, onForgotten() {}, refreshHistory() {}, ...parts,
});

test("an entry says what, when, how long and how far", () => {
  const { entryName, entryFacts } = module();
  const viewing = { title: { title: "Ferry" }, season: 2, episode: 5, episode_end: null, started_at: 9, minutes: 1, finished: true, by_hand: false };
  assert.equal(entryName(viewing), "Ferry, season 2, episode 5");
  assert.equal(entryName({ ...viewing, episode_end: 6 }), "Ferry, season 2, episode 5-6");
  assert.equal(entryName({ ...viewing, episode: null }), "Ferry");
  assert.equal(entryName({ ...viewing, title: null, episode: null }), "A title you can no longer open");
  assert.equal(entryFacts(viewing), "at 9. 1 minute, to the end.");
  assert.equal(entryFacts({ ...viewing, minutes: 0, finished: false }), "at 9. Under a minute.");
  assert.equal(entryFacts({ ...viewing, by_hand: true }), "at 9. Marked watched by hand.");
  const sitting = { title: { title: "Salt" }, device: "Reader", started_at: 9, minutes: 30, from: 0.1, to: 0.354 };
  assert.equal(entryFacts(sitting), "at 9. 30 minutes on Reader, from 10% to 35%.");
  assert.equal(entryFacts({ ...sitting, device: null }), "at 9. 30 minutes, from 10% to 35%.");
});

// Just enough of a page: elements that hold children, attributes and listeners.
class El {
  constructor(tag, props) { Object.assign(this, { tag, attrs: { ...props }, children: [], on: {}, hidden: !!props.hidden }); }
  append(...nodes) { for (const n of nodes) { n.parent = this; this.children.push(n); } }
  replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
  addEventListener(name, fn) { this.on[name] = fn; }
  setAttribute(name, value) { this.attrs[name] = value; }
  getAttribute(name) { return this.attrs[name]; }
  remove() { this.parent.children = this.parent.children.filter((n) => n !== this); }
  beside(by) { return this.parent.children[this.parent.children.indexOf(this) + by] ?? null; }
  get nextElementSibling() { return this.beside(1); }
  get previousElementSibling() { return this.beside(-1); }
  querySelector(tag) { for (const n of this.children) { const hit = n.tag === tag ? n : n.querySelector?.(tag); if (hit) return hit; } return null; }
  focus() { El.focused = this; }
}

// The part over a server with `pages` to give, one after another.
function page(pages, fail) {
  const calls = [];
  let told = 0;
  let asked;
  const h = (tag, props = {}, ...nodes) => {
    const el = new El(tag, props);
    el.append(...nodes.flat(Infinity).filter((n) => n instanceof El));
    el.text = nodes.flat(Infinity).filter((n) => typeof n === "string").join("");
    return el;
  };
  const { historyEntries } = module({
    h, confirmInline: (_, question) => (asked = question), refreshHistory: () => (told += 1),
    api: async (path, options) => {
      calls.push(`${options?.method ?? "GET"} ${path}`);
      if (options?.method === "DELETE") { if (fail) throw fail; return null; }
      return pages.shift();
    },
  });
  const part = historyEntries();
  const [, , kinds, list, status, more] = part.nodes;
  return { calls, part, kinds: kinds.children, list, status, more, asked: () => asked, told: () => told };
}
const entry = (id) => ({ id, title: { title: `T${id}` }, episode: null, started_at: id, minutes: 5, finished: true, by_hand: false });

test("nothing is asked for until a kind is chosen, then a page at a time", async () => {
  const p = page([{ items: [entry(3), entry(2)], next: "2-2" }, { items: [entry(1)], next: null }, { items: [], next: null }]);
  assert.equal(p.part.reload(), null);
  assert.deepEqual(p.calls, []);
  await p.kinds[0].on.click();
  assert.equal(p.more.hidden, false);
  await p.more.on.click();
  assert.equal(p.list.children.length, 3);
  assert.equal(p.more.hidden, true);
  await p.kinds[1].on.click();
  assert.deepEqual(p.calls, ["GET /me/history/viewings?limit=20", "GET /me/history/viewings?limit=20&before=2-2", "GET /me/history/sittings?limit=20"]);
  assert.equal(p.status.textContent, "Nothing here.");
  assert.deepEqual(p.kinds.map((k) => k.attrs["aria-pressed"]), ["false", "true"]);
});

test("deleting asks first, takes that one away and moves on to the next", async () => {
  for (const fail of [null, Object.assign(new Error("gone"), { status: 404 })]) {
    const p = page([{ items: [entry(3), entry(2)], next: null }], fail);
    await p.kinds[0].on.click();
    p.list.children[0].querySelector("button").on.click();
    assert.equal(p.calls.length, 1, "nothing is deleted before the answer");
    assert.match(p.asked().question, /marked watched stays/);
    await p.asked().run();
    assert.equal(p.calls[1], "DELETE /me/history/viewings/3");
    assert.equal(p.list.children.length, 1);
    assert.equal(El.focused, p.list.children[0].querySelector("button"));
    assert.equal(p.told(), 1);
  }
});

test("an entry that couldn't be deleted stays", async () => {
  const p = page([{ items: [entry(3)], next: null }], Object.assign(new Error("busy"), { status: 503 }));
  await p.kinds[0].on.click();
  p.list.children[0].querySelector("button").on.click();
  await assert.rejects(p.asked().run(), /busy/);
  assert.equal(p.list.children.length, 1);
});
